#!/usr/bin/env bash
# The full quality gate. Run before every commit; CI runs the same.
# Fails on any warning: Rust lints are configured in the workspace Cargo.toml,
# TypeScript strictness in apps/desktop/tsconfig.json and eslint.config.js.
#
# The Rust and JavaScript checks run as two lanes at once (or sequentially on
# machines with <= 16 GB RAM to avoid stacking peak RSS). Each lane's output is
# shown when it finishes (or live when sequential), and a failure names the
# step that failed. Written for the bash 3.2 that macOS ships.
#
# CI runs parts of the gate on their own (see .github/workflows/ci.yml):
#   --lane rustfmt       rustfmt (runs anywhere)
#   --lane rust-core     rustfmt, clippy, mergetray-types + mergetray-tools + mergetray-protocols + mergetray-core tests, bindings are current (Linux or macOS)
#   --lane rust-desktop  rustfmt, clippy, mergetray-desktop tests (macOS only)
#   --lane rust          rustfmt, clippy, workspace Rust tests, bindings are current (macOS only)
#   --lane desktop       typecheck, desktop build, eslint, prettier, frontend tests
#   --lane website       website build, script tests
#   --lane licenses      third-party licenses are current
# Repeat --lane to run several, one after another. Without it, everything runs.
#
#   --changed            only the lanes this branch's changes need, chosen by the
#                        same rules as CI (scripts/ci-changes.mjs)
set -euo pipefail
cd "$(dirname "$0")/.."

TIMEFORMAT='Completed in %3R seconds'

usage() {
  echo "Usage: ./scripts/check.sh [--print-plan] [--changed | --lane rustfmt|rust|rust-core|rust-desktop|desktop|website|licenses ...]" >&2
  exit 2
}

add_lane() {
  case "$1" in
    rustfmt|rust|rust-core|rust-desktop|desktop|website|licenses) selected_lanes="$selected_lanes $1" ;;
    *) usage ;;
  esac
}

# Leaves "$@" intact: the lock below re-runs this script with it.
print_plan=0
changed_only=0
selected_lanes=""
lane_next=0
for arg in "$@"; do
  if [ "$lane_next" -eq 1 ]; then
    add_lane "$arg"
    lane_next=0
    continue
  fi
  case "$arg" in
    --print-plan) print_plan=1 ;;
    --changed) changed_only=1 ;;
    --lane) lane_next=1 ;;
    --lane=*) add_lane "${arg#--lane=}" ;;
    *) usage ;;
  esac
done
[ "$lane_next" -eq 0 ] || usage
[ "$changed_only" -eq 0 ] || [ -z "$selected_lanes" ] || usage

# Prints `lane=true|false` for everything that differs from where this branch
# left main: commits, uncommitted edits, and untracked files.
changed_lanes() {
  local base files untracked
  base=$(git merge-base origin/main HEAD 2>/dev/null) || return
  files=$(git -c core.quotePath=false diff --name-only --no-renames "$base") || return
  untracked=$(git -c core.quotePath=false ls-files --others --exclude-standard) || return
  printf '%s\n%s\n' "$files" "$untracked" | node scripts/ci-changes.mjs
}

if [ "$changed_only" -eq 1 ]; then
  if lanes=$(changed_lanes); then
    case "$lanes" in
      *=false*)
        for lane in $lanes; do
          case "$lane" in *=true) add_lane "${lane%=true}" ;; esac
        done
        if [ -z "$selected_lanes" ]; then
          echo "No checks needed for these changes."
          exit 0
        fi
        # Together, the two Rust lanes would compile mergetray-core twice.
        case "$selected_lanes" in
          *" rust-core rust-desktop"*)
            selected_lanes=" rust${selected_lanes# rust-core rust-desktop}" ;;
        esac
        ;;
      # Every lane is needed, so do the ordinary full run.
    esac
  else
    echo "Couldn't compare with origin/main; running every check." >&2
  fi
fi

# mergetray-desktop builds only on macOS; mergetray-core builds on macOS and
# Linux; the other lanes run anywhere.
host_os=$(uname -s)
needs_macos=1
needs_core_os=0
case " $selected_lanes " in
  "  ") ;;
  *" rust "*|*" rust-desktop "*) ;;
  *" rust-core "*) needs_macos=0; needs_core_os=1 ;;
  *) needs_macos=0 ;;
esac
if [ "$needs_macos" -eq 1 ] && [ "$host_os" != "Darwin" ]; then
  echo "MergeTray desktop builds currently support macOS only (detected $host_os)." >&2
  echo "On Linux, run --lane rustfmt, rust-core, desktop, website, or licenses." >&2
  exit 1
fi
if [ "$needs_core_os" -eq 1 ] && [ "$host_os" != "Darwin" ] && [ "$host_os" != "Linux" ]; then
  echo "mergetray-core currently supports macOS and Linux only (detected $host_os)." >&2
  echo "On other platforms, run --lane rustfmt, desktop, website, or licenses." >&2
  exit 1
fi

cores=$(sysctl -n hw.ncpu 2>/dev/null || getconf _NPROCESSORS_ONLN)

validate_positive_int() {
  local name=$1 raw=$2
  case "$raw" in
    ''|*[!0-9]*)
      echo "$name must be a positive integer (got: $raw)" >&2
      exit 2
      ;;
  esac
  if [ "$(( 10#$raw ))" -lt 1 ]; then
    echo "$name must be a positive integer (got: $raw)" >&2
    exit 2
  fi
}

detect_memory_gb() {
  local mem_bytes key val unit gb meminfo
  if [ "$host_os" = Darwin ]; then
    if mem_bytes=$(sysctl -n hw.memsize 2>/dev/null); then
      case "$mem_bytes" in
        ''|*[!0-9]*) ;;
        *)
          if [ "$mem_bytes" -gt 0 ]; then
            gb=$(( (mem_bytes + 536870912) / 1073741824 ))
            [ "$gb" -ge 1 ] || gb=1
            echo "$gb"
            return
          fi
          ;;
      esac
    fi
  fi
  meminfo="${_MERGETRAY_MEMINFO_FILE:-/proc/meminfo}"
  if [ -r "$meminfo" ]; then
    while read -r key val unit; do
      if [ "$key" = "MemTotal:" ]; then
        case "$val" in
          ''|*[!0-9]*) ;;
          *)
            if [ "$val" -gt 0 ]; then
              gb=$(( (val + 524288) / 1048576 ))
              [ "$gb" -ge 1 ] || gb=1
              echo "$gb"
              return
            fi
            ;;
        esac
        break
      fi
    done < "$meminfo"
  fi
}

if [ -n "${CHECK_MEMORY_GB:-}" ]; then
  validate_positive_int CHECK_MEMORY_GB "$CHECK_MEMORY_GB"
  memory_gb=$(( 10#$CHECK_MEMORY_GB ))
else
  memory_gb=$(detect_memory_gb)
fi

ram_max_concurrent=""
ram_rust_jobs_cap=""
ram_js_jobs_cap=""
low_ram_sequential=0
if [ -z "${CI:-}" ] && [ -n "$memory_gb" ]; then
  if [ "$memory_gb" -le 16 ]; then
    ram_max_concurrent=1
    ram_rust_jobs_cap=3
    ram_js_jobs_cap=2
    low_ram_sequential=1
  elif [ "$memory_gb" -le 24 ]; then
    ram_max_concurrent=1
    ram_rust_jobs_cap=4
    ram_js_jobs_cap=2
  elif [ "$memory_gb" -lt 48 ]; then
    ram_max_concurrent=2
  fi
fi

default_max_concurrent=1
if [ -z "${CI:-}" ] && [ -z "${CHECK_NO_LOCK:-}" ]; then
  if [ "$cores" -ge 24 ]; then
    default_max_concurrent=3
  elif [ "$cores" -ge 16 ]; then
    default_max_concurrent=2
  fi
  if [ -n "$ram_max_concurrent" ] && [ "$default_max_concurrent" -gt "$ram_max_concurrent" ]; then
    default_max_concurrent=$ram_max_concurrent
  fi
fi
max_concurrent="${CHECK_MAX_CONCURRENT:-$default_max_concurrent}"
validate_positive_int CHECK_MAX_CONCURRENT "$max_concurrent"
max_concurrent=$(( 10#$max_concurrent ))

default_cpu_percent=75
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
cpu_percent=$(( 10#$cpu_percent ))
if [ "$cpu_percent" -lt 1 ] || [ "$cpu_percent" -gt 100 ]; then
  echo "CHECK_CPU_PERCENT must be an integer between 1 and 100 (got: $cpu_percent)" >&2
  exit 2
fi

check_js_jobs=""
if [ -n "${CHECK_JS_JOBS:-}" ]; then
  validate_positive_int CHECK_JS_JOBS "$CHECK_JS_JOBS"
  check_js_jobs=$(( 10#$CHECK_JS_JOBS ))
fi

# Locally on macOS, run everything at utility priority, so apps in use get the
# processor first. The tests' git and agent processes inherit it; `renice` alone
# doesn't change how macOS shares out its cores.
if [ -z "${CI:-}" ] && [ -z "${_MERGETRAY_CHECK_PRIORITY:-}" ] && [ "$cpu_percent" -lt 100 ] \
  && [ "$host_os" = Darwin ] && command -v taskpolicy >/dev/null 2>&1; then
  export _MERGETRAY_CHECK_PRIORITY=1
  exec taskpolicy -c utility ./scripts/check.sh "$@"
fi

# Locally, target ~75% of cores across a RAM- and core-aware lock pool (1 slot
# on <= 24 GB RAM or < 16 cores; up to 2 slots on 16+ cores / < 48 GB RAM; up
# to 3 slots on 24+ cores / 48+ GB RAM) so multiple worktrees make progress
# without pegging CPU or thrashing swap. On <= 16 GB RAM, Rust and JS lanes run
# sequentially and default build/JS jobs are capped (<= 3 / <= 2; <= 4 / <= 2 on
# <= 24 GB). Each run sizes its budget from the slots active when it starts (and
# re-checks active slots before starting Rust tests), so runs starting together
# stay within the cap while an already-running solo check keeps its in-flight
# jobs/threads if others join later. CI uses all cores.
# Override with CHECK_CPU_PERCENT=<1-100>, CHECK_MAX_CONCURRENT=<N>,
# CHECK_MEMORY_GB=<N>, CARGO_BUILD_JOBS=<N>, CHECK_JS_JOBS=<N>, or CHECK_NO_LOCK=1.
if [ -z "${CI:-}" ]; then
  if [ -z "${CHECK_NO_LOCK:-}" ] && [ -z "${_MERGETRAY_CHECK_LOCKED:-}" ] \
    && command -v perl >/dev/null 2>&1; then
    lock_file="${CHECK_LOCK_FILE:-/tmp/mergetray-check-$(id -u).lock}"
    export _MERGETRAY_CHECK_LOCKED=1
    exec perl -e '
      use Fcntl qw(:flock F_GETFD F_SETFD FD_CLOEXEC SEEK_SET);
      my $base = shift @ARGV;
      my $max = shift @ARGV;
      sub slot_path {
        my ($slot) = @_;
        return $slot == 1 ? $base : "$base.$slot";
      }
      my ($my_slot, $my_fh);
      my $waited = 0;
      while (!defined $my_slot) {
        my $opened = 0;
        for my $slot (1 .. $max) {
          open(my $fh, "+>>", slot_path($slot)) or next;
          $opened++;
          if (flock($fh, LOCK_EX | LOCK_NB)) {
            $my_slot = $slot;
            $my_fh = $fh;
            last;
          }
          close($fh);
        }
        last if defined $my_slot || $opened == 0;
        if (!$waited) {
          if ($max == 1) {
            print STDERR "Waiting for another check.sh run to finish...\n";
          } else {
            print STDERR "Waiting for a check.sh slot (all $max busy)...\n";
          }
          $waited = 1;
        }
        select(undef, undef, undef, 0.2);
      }
      if (defined $my_slot) {
        # Record our PID (preserved across exec) so other runs can count active
        # slots without taking transient locks on free slots.
        truncate($my_fh, 0);
        seek($my_fh, 0, SEEK_SET);
        syswrite($my_fh, "$$\n");
        my $active = 1;
        for my $slot (1 .. $max) {
          next if $slot == $my_slot;
          open(my $fh, "<", slot_path($slot)) or next;
          my $line = <$fh>;
          close($fh);
          if (defined $line && $line =~ /^(\d+)$/ && $1 > 0 && kill(0, $1)) {
            $active++;
          }
        }
        my $flags = fcntl($my_fh, F_GETFD, 0);
        fcntl($my_fh, F_SETFD, $flags & ~FD_CLOEXEC) if defined $flags;
        $ENV{_MERGETRAY_LOCK_FD} = fileno($my_fh);
        $ENV{_MERGETRAY_LOCK_SLOT} = $my_slot;
        $ENV{_MERGETRAY_ACTIVE_SLOTS} = $active;
        $ENV{_MERGETRAY_LOCK_FILE} = $base;
        $ENV{_MERGETRAY_MAX_CONCURRENT} = $max;
      }
      exec @ARGV;
    ' "$lock_file" "$max_concurrent" "./scripts/check.sh" "$@"
  fi
  renice -n 10 $$ >/dev/null 2>&1 || true
fi

total_budget=$(( (cores * cpu_percent + 50) / 100 ))
if [ "$total_budget" -lt 1 ]; then
  total_budget=1
elif [ "$total_budget" -gt "$cores" ]; then
  total_budget=$cores
fi

active_slots="${_MERGETRAY_ACTIVE_SLOTS:-1}"
if [ -n "${CI:-}" ] || [ -n "${CHECK_NO_LOCK:-}" ] || [ "$max_concurrent" -le 1 ]; then
  budget=$total_budget
else
  budget=$(( total_budget / active_slots ))
  # When running solo in a multi-slot pool with the default CPU percentage, keep
  # the single run near ~50% of cores so incoming sessions still have headroom.
  if [ "$active_slots" -eq 1 ] && [ -z "${CHECK_CPU_PERCENT:-}" ]; then
    solo_cap=$(( (total_budget * 2 + 1) / 3 ))
    if [ "$budget" -gt "$solo_cap" ]; then
      budget=$solo_cap
    fi
  fi
fi
if [ "$budget" -lt 1 ]; then
  budget=1
fi

lane_mode=parallel
if [ -n "$selected_lanes" ] || [ "$low_ram_sequential" -eq 1 ]; then
  lane_mode=sequential
fi

if [ "$lane_mode" = sequential ]; then
  # Selected lanes and low-RAM sequential runs execute one lane at a time, so
  # each starts from the whole budget before any RAM caps apply.
  rust_jobs=$budget
  js_jobs=$budget
elif [ -n "${CI:-}" ] && [ -z "${CHECK_CPU_PERCENT:-}" ]; then
  rust_jobs=$budget
  js_jobs=$(( budget > 1 ? budget / 2 : 1 ))
else
  # Reserve a small slice for the short JS lane so both parallel lanes stay
  # within the overall budget while keeping Rust multi-core on 8–10 core Macs.
  if [ "$budget" -ge 12 ]; then
    js_jobs=3
  elif [ "$budget" -ge 5 ]; then
    js_jobs=2
  else
    js_jobs=1
  fi
  rust_jobs=$(( budget > js_jobs ? budget - js_jobs : 1 ))
fi

if [ -n "$ram_rust_jobs_cap" ] && [ "$rust_jobs" -gt "$ram_rust_jobs_cap" ]; then
  rust_jobs=$ram_rust_jobs_cap
fi
if [ -n "$ram_js_jobs_cap" ] && [ "$js_jobs" -gt "$ram_js_jobs_cap" ]; then
  js_jobs=$ram_js_jobs_cap
fi
if [ -n "$check_js_jobs" ]; then
  js_jobs=$check_js_jobs
fi

eslint_concurrency=$js_jobs
if [ "$js_jobs" -le 1 ]; then
  eslint_concurrency=off
fi

export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$rust_jobs}"

# Past about ten at once machine-wide, macOS spends more time in the kernel on
# the tests' git and agent processes than the tests spend working: 28 threads
# took 85s, 10 took 37s. Scale threads down to 12 / active_slots when multiple
# slots are active (re-checked before starting cargo test, so runs starting
# tests together stay <= 12 threads; an already-running test process isn't
# resized if another run joins later).
test_threads_for_active() {
  local active=$1 cap
  if [ "$active" -le 1 ]; then
    cap=10
  else
    cap=$(( 12 / active ))
    if [ "$cap" -lt 1 ]; then
      cap=1
    fi
  fi
  if [ "$rust_jobs" -lt "$cap" ]; then
    echo "$rust_jobs"
  else
    echo "$cap"
  fi
}

clear_lock_slot() {
  if [ -n "${_MERGETRAY_LOCK_SLOT:-}" ] && [ -n "${_MERGETRAY_LOCK_FILE:-}" ]; then
    local slot_file="$_MERGETRAY_LOCK_FILE"
    if [ "$_MERGETRAY_LOCK_SLOT" -gt 1 ]; then
      slot_file="${_MERGETRAY_LOCK_FILE}.${_MERGETRAY_LOCK_SLOT}"
    fi
    : > "$slot_file" 2>/dev/null || true
  fi
}

count_active_slots() {
  if [ -z "${_MERGETRAY_LOCK_SLOT:-}" ] || [ -z "${_MERGETRAY_LOCK_FILE:-}" ] \
    || [ "${_MERGETRAY_MAX_CONCURRENT:-1}" -le 1 ] \
    || ! command -v perl >/dev/null 2>&1; then
    echo "${_MERGETRAY_ACTIVE_SLOTS:-1}"
    return
  fi
  perl -e '
    my ($base, $max, $mine) = @ARGV;
    my $active = 1;
    for my $slot (1 .. $max) {
      next if $slot == $mine;
      my $path = $slot == 1 ? $base : "$base.$slot";
      open(my $fh, "<", $path) or next;
      my $line = <$fh>;
      close($fh);
      if (defined $line && $line =~ /^(\d+)$/ && $1 > 0 && kill(0, $1)) {
        $active++;
      }
    }
    print "$active\n";
  ' "$_MERGETRAY_LOCK_FILE" "$_MERGETRAY_MAX_CONCURRENT" "$_MERGETRAY_LOCK_SLOT"
}

user_rust_test_threads="${RUST_TEST_THREADS:-}"
if [ -n "$user_rust_test_threads" ]; then
  export RUST_TEST_THREADS="$user_rust_test_threads"
else
  export RUST_TEST_THREADS="$(test_threads_for_active "$active_slots")"
fi

if [ "$print_plan" -eq 1 ]; then
  printf 'CORES=%s\nMEMORY_GB=%s\nMAX_CONCURRENT=%s\nLOCK_SLOT=%s\nACTIVE_SLOTS=%s\nTOTAL_BUDGET=%s\nBUDGET=%s\nLANE_MODE=%s\nCARGO_BUILD_JOBS=%s\nJS_JOBS=%s\nRUST_TEST_THREADS=%s\n' \
    "$cores" "${memory_gb:-unknown}" "$max_concurrent" "${_MERGETRAY_LOCK_SLOT:-none}" "$active_slots" \
    "$total_budget" "$budget" "$lane_mode" "$CARGO_BUILD_JOBS" "$js_jobs" "$RUST_TEST_THREADS"
  clear_lock_slot
  exit 0
fi

# Lane output goes to files; keep the colors a terminal would get.
if [ -t 1 ]; then
  export CARGO_TERM_COLOR=always FORCE_COLOR=1
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/mergetray-check.XXXXXX")
lane_pids=""
lane_pid_list=""
stop_lanes() {
  for pid in $lane_pids; do
    kill -TERM -- "-$pid" 2>/dev/null || true
  done
}
trap 'stop_lanes; clear_lock_slot; rm -rf "$work"' EXIT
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

rustfmt_lane() {
  check "rustfmt" cargo fmt --all --check
}

rust_lane() {
  rustfmt_lane || return
  check "clippy (warnings are errors)" \
    cargo clippy --workspace --all-targets --locked -- -D warnings || return
  local test_threads="$RUST_TEST_THREADS"
  if [ -z "$user_rust_test_threads" ]; then
    test_threads=$(test_threads_for_active "$(count_active_slots)")
  fi
  check "rust tests (also regenerates TypeScript bindings, $test_threads threads)" \
    env RUST_TEST_THREADS="$test_threads" \
    cargo test --workspace --locked --quiet \
    --config "env.TS_RS_EXPORT_DIR.value=\"$bindings\"" \
    --config 'env.TS_RS_EXPORT_DIR.force=true'
}

rust_core_lane() {
  check "rustfmt" cargo fmt --all --check || return
  if [ -z "${CI:-}" ]; then
    core_clippy || return
    core_tests
    return
  fi
  # Clippy keeps about one core busy, so on CI it runs beside the tests. Its own
  # target directory keeps the two from waiting on each other's build lock.
  local status=0 clippy_pid
  CARGO_TARGET_DIR=target/clippy core_clippy > "$work/clippy.log" 2>&1 &
  clippy_pid=$!
  core_tests || status=$?
  wait "$clippy_pid" || status=$?
  cat "$work/clippy.log"
  return "$status"
}

core_clippy() {
  check "clippy (rust-core, warnings are errors)" \
    cargo clippy -p mergetray-types -p mergetray-tools -p mergetray-protocols -p mergetray-core --all-targets --locked -- -D warnings
}

core_tests() {
  local test_threads="$RUST_TEST_THREADS"
  if [ -z "$user_rust_test_threads" ]; then
    test_threads=$(test_threads_for_active "$(count_active_slots)")
  fi
  check "rust-core tests (also regenerates TypeScript bindings, $test_threads threads)" \
    env RUST_TEST_THREADS="$test_threads" \
    cargo test -p mergetray-types -p mergetray-tools -p mergetray-protocols -p mergetray-core --locked --quiet \
    --config "env.TS_RS_EXPORT_DIR.value=\"$bindings\"" \
    --config 'env.TS_RS_EXPORT_DIR.force=true'
}

rust_desktop_lane() {
  check "rustfmt" cargo fmt --all --check || return
  check "clippy (mergetray-desktop, warnings are errors)" \
    cargo clippy -p mergetray-desktop --all-targets --locked -- -D warnings || return
  local test_threads="$RUST_TEST_THREADS"
  if [ -z "$user_rust_test_threads" ]; then
    test_threads=$(test_threads_for_active "$(count_active_slots)")
  fi
  check "mergetray-desktop tests ($test_threads threads)" \
    env RUST_TEST_THREADS="$test_threads" \
    cargo test -p mergetray-desktop --locked --quiet
}

website_lane() {
  check "website build" node scripts/build-website.mjs || return
  check "script tests" \
    node --test "--test-concurrency=$js_jobs" scripts/*.test.mjs
}

# A subshell, so changing directory doesn't affect later lanes.
desktop_lane() (
  cd apps/desktop
  check "typecheck" pnpm exec tsc --noEmit -p . --incremental || return
  check "desktop build" pnpm exec vite build || return
  check "eslint (warnings are errors)" \
    pnpm exec eslint . --max-warnings 0 --concurrency "$eslint_concurrency" || return
  check "prettier" pnpm exec prettier --check src || return
  check "frontend tests" pnpm exec vitest run --maxWorkers "$js_jobs"
)

js_lane() {
  website_lane || return
  desktop_lane
}

licenses_lane() {
  check "third-party licenses are current" node scripts/generate-third-party-licenses.mjs --check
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

run_lane() {
  case "$1" in
    rustfmt) rustfmt_lane ;;
    rust) rust_lane ;;
    rust-core) rust_core_lane ;;
    rust-desktop) rust_desktop_lane ;;
    desktop) desktop_lane ;;
    website) website_lane ;;
    licenses) licenses_lane ;;
    js) js_lane ;;
    *) return 2 ;;
  esac
}

# Each lane runs in its own process group (job control), so stopping the
# script stops everything a lane started.
# start_lane LANE [LOG]: runs LANE in the background, with output to LOG, or
# to this script's output if there's no LOG.
start_lane() {
  local lane=$1 log=${2:-}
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
    if [ -n "$log" ]; then
      run_lane "$lane" < /dev/null > "$log" 2>&1 || status=$?
    else
      run_lane "$lane" < /dev/null || status=$?
    fi
    echo "$status" > "$work/$lane.status.tmp"
    mv "$work/$lane.status.tmp" "$work/$lane.status"
  } &
  lane_pids="$lane_pids $!"
  lane_pid_list="$lane_pid_list $lane:$!"
  set +m
}

# lane_status LANE: prints LANE's exit status, or nothing while it's still
# running. A lane that ended without recording one (say, the disk was full)
# failed.
lane_status() {
  local lane=$1 entry pid=""
  if [ -f "$work/$lane.status" ]; then
    cat "$work/$lane.status"
    return
  fi
  for entry in $lane_pid_list; do
    if [ "${entry%%:*}" = "$lane" ]; then pid=${entry#*:}; fi
  done
  if [ -n "$pid" ] && ! kill -0 "$pid" 2>/dev/null; then
    # It may have recorded one just before ending.
    if [ -f "$work/$lane.status" ]; then
      cat "$work/$lane.status"
    else
      echo "The $lane checks ended without recording a result." >&2
      echo 1
    fi
  fi
}

# finish: prints the summary of failed steps and exits.
finish() {
  if [ -s "$work/failed" ]; then
    printf '\n\033[1;31mFailed:\033[0m\n' >&2
    sed 's/^/  /' "$work/failed" >&2
    exit 1
  fi
  if [ -n "${1:-}" ]; then
    # A lane stopped without a failing step, which shouldn't happen.
    printf '\n\033[1;31mThe%s checks stopped unexpectedly.\033[0m\n' "$1" >&2
    exit 1
  fi
  printf '\n\033[1;32mAll checks passed.\033[0m\n'
  exit 0
}

# Selected lanes run one at a time, with output as it happens. A failing lane
# doesn't stop the next, so one run reports every failure. Each still runs in
# the background through start_lane, so a signal stops it at once and its
# commands don't hold the lock. (`wait` returns early when a trapped signal
# arrives; the EXIT trap then stops the lane's process group.)
if [ -n "$selected_lanes" ]; then
  failed_lanes=""
  for lane in $selected_lanes; do
    printf '\n\033[1;34m━━ %s checks ━━\033[0m\n' "$lane"
    start_lane "$lane"
    wait $lane_pids || true
    lane_pids=""
    status=$(lane_status "$lane")
    if [ "$status" -eq 0 ] && { [ "$lane" = rust ] || [ "$lane" = rust-core ]; }; then
      copy_bindings
      check "bindings are committed and current" bindings_current || status=$?
    fi
    if [ "$status" -ne 0 ]; then
      failed_lanes="$failed_lanes $lane"
    fi
  done
  finish "$failed_lanes"
fi

title() {
  case $1 in
    rust) echo "Rust" ;;
    js) echo "JavaScript" ;;
  esac
}

mode_label="in parallel"
if [ "$lane_mode" = sequential ]; then
  mode_label="sequentially"
fi
if [ -n "${_MERGETRAY_LOCK_SLOT:-}" ] && [ "$max_concurrent" -gt 1 ]; then
  printf '\033[1mRunning the Rust and JavaScript checks %s (slot %s/%s, %s active; Rust: %s jobs, JS: %s workers)…\033[0m\n' \
    "$mode_label" "$_MERGETRAY_LOCK_SLOT" "$max_concurrent" "$active_slots" "$CARGO_BUILD_JOBS" "$js_jobs"
else
  printf '\033[1mRunning the Rust and JavaScript checks %s (Rust: %s jobs, JS: %s workers)…\033[0m\n' \
    "$mode_label" "$CARGO_BUILD_JOBS" "$js_jobs"
fi

failed_lanes=""
if [ "$lane_mode" = sequential ]; then
  for lane in rust js; do
    printf '\n\033[1;34m━━ %s checks ━━\033[0m\n' "$(title "$lane")"
    start_lane "$lane"
    wait $lane_pids || true
    lane_pids=""
    status=$(lane_status "$lane")
    if [ "$status" != 0 ]; then
      failed_lanes="$failed_lanes $lane"
    fi
  done
else
  start_lane rust "$work/rust.log"
  start_lane js "$work/js.log"

  # Show each lane's output as soon as it finishes.
  remaining="rust js"
  while [ -n "$remaining" ]; do
    still=""
    for lane in $remaining; do
      status=$(lane_status "$lane")
      if [ -n "$status" ]; then
        printf '\n\033[1;34m━━ %s checks ━━\033[0m\n' "$(title "$lane")"
        cat "$work/$lane.log"
        if [ "$status" != 0 ]; then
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
fi

copy_bindings
if [ -z "$failed_lanes" ]; then
  check "bindings are committed and current" bindings_current || true
  licenses_lane || true
fi

finish "$failed_lanes"
