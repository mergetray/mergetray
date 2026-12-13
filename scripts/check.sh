#!/usr/bin/env bash
# The full quality gate. Run before every commit; CI runs the same.
# Fails on any warning: Rust lints are configured in the workspace Cargo.toml,
# TypeScript strictness in apps/desktop/tsconfig.json and eslint.config.js.
#
# The Rust and JavaScript checks run as two lanes at once. Each lane's output
# is shown when the lane finishes, and a failure names the step that failed.
# Written for the bash 3.2 that macOS ships.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "$(uname -s)" != "Darwin" ]; then
  echo "MergeTray currently supports macOS only (detected $(uname -s))." >&2
  exit 1
fi

TIMEFORMAT='Completed in %3R seconds'

# Locally, cap total CPU usage to ~50% of cores and serialize concurrent runs
# across worktrees so multiple streams don't peg the machine. CI uses all cores.
# Override with CHECK_CPU_PERCENT=<1-100> or CHECK_NO_LOCK=1.
if [ -z "${CI:-}" ]; then
  if [ -z "${CHECK_NO_LOCK:-}" ] && [ -z "${_MERGETRAY_CHECK_LOCKED:-}" ] \
    && command -v perl >/dev/null 2>&1; then
    lock_file="${CHECK_LOCK_FILE:-/tmp/mergetray-check-$(id -u).lock}"
    export _MERGETRAY_CHECK_LOCKED=1
    exec perl -e '
      use Fcntl qw(:flock F_GETFD F_SETFD FD_CLOEXEC);
      my $lock = shift @ARGV;
      open(my $fh, "+>>", $lock) or exec @ARGV;
      if (!flock($fh, LOCK_EX | LOCK_NB)) {
        print STDERR "Waiting for another check.sh run to finish...\n";
        flock($fh, LOCK_EX) or exec @ARGV;
      }
      my $flags = fcntl($fh, F_GETFD, 0);
      fcntl($fh, F_SETFD, $flags & ~FD_CLOEXEC) if defined $flags;
      $ENV{_MERGETRAY_LOCK_FD} = fileno($fh);
      exec @ARGV;
    ' "$lock_file" "./scripts/check.sh" "$@"
  fi
  renice -n 10 $$ >/dev/null 2>&1 || true
fi

cores=$(sysctl -n hw.ncpu)
default_cpu_percent=50
if [ -n "${CI:-}" ]; then
  default_cpu_percent=100
fi
cpu_percent="${CHECK_CPU_PERCENT:-$default_cpu_percent}"
case "$cpu_percent" in
  ''|*[!0-9]*)
    echo "CHECK_CPU_PERCENT must be an integer between 1 and 100 (got: $cpu_percent)" >&2
    exit 2
    ;;
esac
if [ "$cpu_percent" -lt 1 ] || [ "$cpu_percent" -gt 100 ]; then
  echo "CHECK_CPU_PERCENT must be an integer between 1 and 100 (got: $cpu_percent)" >&2
  exit 2
fi
budget=$(( (cores * 10#$cpu_percent + 50) / 100 ))
if [ "$budget" -lt 1 ]; then
  budget=1
elif [ "$budget" -gt "$cores" ]; then
  budget=$cores
fi

if [ -n "${CI:-}" ] && [ -z "${CHECK_CPU_PERCENT:-}" ]; then
  rust_jobs=$budget
  js_jobs=$(( budget > 1 ? budget / 2 : 1 ))
else
  # Reserve a small slice for the short JS lane so both parallel lanes stay
  # within the overall budget while keeping Rust multi-core on 8–10 core Macs.
  js_jobs=$(( budget >= 5 ? 2 : 1 ))
  rust_jobs=$(( budget > js_jobs ? budget - js_jobs : 1 ))
fi

eslint_concurrency=$js_jobs
if [ "$js_jobs" -le 1 ]; then
  eslint_concurrency=off
fi

export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$rust_jobs}"
# Past about ten at once, macOS spends more time in the kernel on the tests' git
# and agent processes than the tests spend working: 28 threads took 85s, 10 took 37s.
export RUST_TEST_THREADS="${RUST_TEST_THREADS:-$(( rust_jobs < 10 ? rust_jobs : 10 ))}"

# Lane output goes to files; keep the colors a terminal would get.
if [ -t 1 ]; then
  export CARGO_TERM_COLOR=always FORCE_COLOR=1
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/mergetray-check.XXXXXX")
lane_pids=""
stop_lanes() {
  for pid in $lane_pids; do
    kill -TERM -- "-$pid" 2>/dev/null || true
  done
}
trap 'stop_lanes; rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# /usr/bin/git on macOS is a stub that runs xcrun on every call, about doubling
# the cost of each of the tests' thousands of git commands. Put the selected
# developer tools' git first instead. Its git-core folder holds git and its own
# helpers, which git puts on PATH anyway, so compilers still go through xcrun.
# (A symlink elsewhere won't do: git finds its helpers relative to the link.)
if [ "$(command -v git)" = /usr/bin/git ] \
  && developer=$(xcode-select -p 2>/dev/null) \
  && [ -x "$developer/usr/libexec/git-core/git" ]; then
  export PATH="$developer/usr/libexec/git-core:$PATH"
fi

step() { printf '\n\033[1m==> %s\033[0m\n' "$1"; }

# check NAME COMMAND...: runs one step, and on failure records its name for the
# summary. Lanes chain steps with `|| return`, so the first failure ends the lane.
check() {
  local name=$1 status=0
  shift
  step "$name"
  time "$@" || status=$?
  if [ "$status" -ne 0 ]; then
    printf '%s\n' "$name" >> "$work/failed"
  fi
  return "$status"
}

# Isolate fake provider temp files inside $work so check runs leave nothing in $TMPDIR.
export MERGETRAY_FAKE_STATE_DIR="$work/fake-state"

# Tests export bindings here rather than over the committed ones, which the
# JavaScript lane is reading at the same time; they're copied in afterwards.
bindings="$work/bindings"

rust_lane() {
  check "rustfmt" cargo fmt --all --check || return
  check "clippy (warnings are errors)" \
    cargo clippy --workspace --all-targets --locked -- -D warnings || return
  check "rust tests (also regenerates TypeScript bindings)" \
    cargo test --workspace --locked --quiet \
    --config "env.TS_RS_EXPORT_DIR.value=\"$bindings\"" \
    --config 'env.TS_RS_EXPORT_DIR.force=true'
}

js_lane() {
  check "docs build" \
    env ASTRO_TELEMETRY_DISABLED=1 pnpm --filter docs build || return
  check "script tests" \
    node --test "--test-concurrency=$js_jobs" scripts/*.test.mjs || return
  cd apps/desktop
  check "typecheck" pnpm exec tsc --noEmit -p . --incremental || return
  check "desktop build" pnpm exec vite build || return
  check "eslint (warnings are errors)" \
    pnpm exec eslint . --max-warnings 0 --concurrency "$eslint_concurrency" || return
  check "prettier" pnpm exec prettier --check src || return
  check "frontend tests" pnpm exec vitest run --maxWorkers "$js_jobs"
}

# Copies freshly exported bindings over the committed ones and removes files
# no longer emitted, so stale bindings cannot linger.
copy_bindings() {
  local file
  [ -d "$bindings" ] || return 0
  (cd "$bindings" && find . -type f) | while IFS= read -r file; do
    if ! cmp -s "$bindings/$file" "apps/desktop/src/bindings/$file"; then
      mkdir -p "$(dirname "apps/desktop/src/bindings/$file")"
      cp "$bindings/$file" "apps/desktop/src/bindings/$file"
    fi
  done
  if [ -d apps/desktop/src/bindings ]; then
    (cd apps/desktop/src/bindings && find . -type f) | while IFS= read -r file; do
      if [ ! -f "$bindings/$file" ]; then
        rm -f "apps/desktop/src/bindings/$file"
      fi
    done
  fi
}

bindings_current() {
  if ! git diff --quiet -- apps/desktop/src/bindings \
    || [ -n "$(git ls-files --others --exclude-standard apps/desktop/src/bindings)" ]; then
    echo "TypeScript bindings changed. Commit apps/desktop/src/bindings." >&2
    git status --short apps/desktop/src/bindings >&2
    return 1
  fi
}

# Each lane runs in its own process group (job control), so stopping the
# script stops everything a lane started.
start_lane() {
  local lane=$1
  set -m
  {
    case "${_MERGETRAY_LOCK_FD:-}" in
      ''|*[!0-9]*) ;;
      *)
        if [ "$_MERGETRAY_LOCK_FD" -ge 3 ]; then
          eval "exec ${_MERGETRAY_LOCK_FD}>&-"
        fi
        unset _MERGETRAY_LOCK_FD
        ;;
    esac
    status=0
    "${lane}_lane" < /dev/null > "$work/$lane.log" 2>&1 || status=$?
    echo "$status" > "$work/$lane.status.tmp"
    mv "$work/$lane.status.tmp" "$work/$lane.status"
  } &
  lane_pids="$lane_pids $!"
  set +m
}

printf '\033[1mRunning the Rust and JavaScript checks in parallel (Rust: %s jobs, JS: %s workers)…\033[0m\n' \
  "$CARGO_BUILD_JOBS" "$js_jobs"
start_lane rust
start_lane js

title() {
  case $1 in
    rust) echo "Rust" ;;
    js) echo "JavaScript" ;;
  esac
}

# Show each lane's output as soon as it finishes.
failed_lanes=""
remaining="rust js"
while [ -n "$remaining" ]; do
  still=""
  for lane in $remaining; do
    if [ -f "$work/$lane.status" ]; then
      printf '\n\033[1;34m━━ %s checks ━━\033[0m\n' "$(title "$lane")"
      cat "$work/$lane.log"
      if [ "$(cat "$work/$lane.status")" != 0 ]; then
        failed_lanes="$failed_lanes $lane"
      fi
    else
      still="$still $lane"
    fi
  done
  remaining=$still
  [ -z "$remaining" ] || sleep 0.2
done
lane_pids=""

copy_bindings
if [ -z "$failed_lanes" ]; then
  check "bindings are committed and current" bindings_current || true
  check "third-party licenses are current" node scripts/generate-third-party-licenses.mjs --check || true
fi

if [ -s "$work/failed" ]; then
  printf '\n\033[1;31mFailed:\033[0m\n' >&2
  sed 's/^/  /' "$work/failed" >&2
  exit 1
fi
if [ -n "$failed_lanes" ]; then
  # A lane stopped without a failing step, which shouldn't happen.
  printf '\n\033[1;31mThe%s checks stopped unexpectedly.\033[0m\n' "$failed_lanes" >&2
  exit 1
fi

printf '\n\033[1;32mAll checks passed.\033[0m\n'
