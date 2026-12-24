#!/bin/bash
# Opens this build of Phux beside an installed one: its own server, settings, sessions and home folder,
# all in `data` next to this file. macOS itself may keep window state for sh.phux.rune.blood-try in
# ~/Library; nothing is written under the installed app's names.
#   bash try-phux.sh
# The trial's server stops ten minutes after the window closes.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
data="$here/data"
# A socket's path may have 104 bytes at most, so it cannot be in the folder.
run="/tmp/phux-try-$(id -u)"
mkdir -p "$data/home" "$data/prefs"
# Without one zsh asks its questions for new users.
touch "$data/home/.zshrc"
mkdir -m 700 "$run" 2>/dev/null || [[ -O "$run" && ! -L "$run" ]] || {
  echo "error: $run belongs to someone else" >&2
  exit 1
}
# The build is signed for no developer account, and a browser marks what it downloads. macOS would
# refuse to open the two together.
xattr -dr com.apple.quarantine "$here" 2>/dev/null || true

# Nothing of the caller's environment: it may name the installed server.
clean=(env -i HOME="$data/home" RUNE_PREFS_DIR="$data/prefs"
  USER="$(id -un)" LOGNAME="$(id -un)" SHELL="${SHELL:-/bin/zsh}" LANG="${LANG:-en_US.UTF-8}"
  TERM=xterm-256color TMPDIR="${TMPDIR:-/tmp}"
  PATH=/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
  PHUX_PROFILE=blood-try PHUX_NO_AUTO_LISTEN=1 PHUX_NO_UPDATE_CHECK=1
  PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE=600)
"${clean[@]}" "$here/phux" --socket "$run/s" server --ensure
exec "${clean[@]}" "$here/Phux Blood.app/Contents/MacOS/phux-rune" \
  --socket "$run/s" --phux "$here/phux" "$@"
