#!/usr/bin/env bash
# Builds a release MergeTray.app and installs it in /Applications, so there's
# a local app to use while `pnpm dev` restarts on every change.
# CI versions must be updated through the app, not replaced by this local build.
#
# The installed app keeps its own data, separate from `pnpm dev`: the
# mergetray.sqlite database (next to mergetray-dev.sqlite) and worktrees in
# ~/.mergetray/worktrees.
set -euo pipefail
cd "$(dirname "$0")/.."

if ! command -v cargo >/dev/null 2>&1; then
  echo "Rust is required to build MergeTray. Install Rust and make sure cargo is on your PATH, then run pnpm install:app again." >&2
  exit 1
fi

app=/Applications/MergeTray.app
built=target/release/bundle/macos/MergeTray.app

local_version=$(node -p 'require("./apps/desktop/src-tauri/tauri.conf.json").version')
check_install_target() {
  if [ -e "$app" ]; then
    local installed_version
    installed_version=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")
    if [ "$installed_version" != "$local_version" ]; then
      echo "Refusing to replace installed MergeTray $installed_version with local $local_version, which has no update feed. Use in-app updates for CI builds, or pnpm dev for development." >&2
      exit 1
    fi
  fi
  # Replacing a running app would end its terminals and agents mid-work.
  if pgrep -f "^$app/Contents/MacOS/" >/dev/null; then
    echo "MergeTray is running. Quit it first; its terminals and agent sessions end when it quits." >&2
    exit 1
  fi
}
check_install_target

commit=$(git rev-parse --short HEAD)
if [ -n "$(git status --porcelain)" ]; then
  commit="$commit, with uncommitted changes"
fi

# Compiled in, so the app's footer says which commit is installed.
MERGETRAY_BUILD_COMMIT="$commit" pnpm build:app
check_install_target
rm -rf "$app"
ditto "$built" "$app"
echo "Installed $app (built from $commit)."
# Open it with the environment the Dock or Finder would give it, not this
# shell's: a shell inside an agent's sandbox carries a proxy only the sandbox
# can reach, and Claude Code's session markers.
env -i HOME="$HOME" USER="$USER" LOGNAME="$USER" SHELL="${SHELL:-/bin/zsh}" \
  TMPDIR="${TMPDIR:-/tmp}" PATH=/usr/bin:/bin:/usr/sbin:/sbin open "$app"
