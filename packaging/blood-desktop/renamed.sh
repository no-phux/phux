# shellcheck shell=bash disable=SC2154
# On a Mac: what a person made of the app that they have still leads to it after an update, and after the way back. That
# is an entry in the Dock, a bookmark as other apps and the login items keep one, and the app itself, which is open.
# Sourced by stable-update.sh, from whose FROM it starts. It changes the Dock of whoever runs it, so only for CI.
# It goes on after a failure, and `missed` then counts them.
probe="$work/mac-probe"
apps="$work/apps"
open_pid=
missed=0
ok() { echo "ok    $*"; }
miss() { echo "FAIL  $*"; missed=$((missed + 1)); }
# The system may leave /private out of the path.
in_app() { /bin/ps -axo pid=,comm= | sed -nE "s#^ *([0-9]+) (/private)?${apps#/private}/(.*)/$program\$#\1 \3#p"; }
opened() { # NAME [NOT_PID]: it runs by that name
  local found
  found="$(in_app | awk -v name="$1" -v not_pid="${2:-0}" '{ pid = $1; sub(/^[0-9]+ /, ""); if ($0 == name && pid != not_pid) print pid }' | head -1)"
  [ -n "$found" ] && open_pid=$found
}
shown() { "$probe" windows "$open_pid" >/dev/null; }
ends() { # the open app, which may ask first
  kill "$open_pid" 2>/dev/null || return 0
  until_ok bash -c '! kill -0 "$1" 2>/dev/null' _ "$open_pid" || { miss "the app does not end"; kill -KILL "$open_pid" || true; }
}
dock() { /usr/bin/pgrep -x Dock | head -1; }
# The Dock has the settings of the account, whatever HOME is here.
prefs() { HOME="$(eval "echo ~$(id -un)")" /usr/bin/defaults "$@"; }
in_dock() { # NAME...: an entry with one of these names is pressed
  local name
  for name in "$@"; do if "$probe" press "$(dock)" "${name%.app}" 2>/dev/null; then return 0; fi; done
  return 1
}
from_dock() { # NAME NOT_PID [OTHER_NAME]: its entry opens it. A Dock that just started may not hear the first press.
  local name=$1 not_pid=$2
  for _ in 1 2 3; do
    until_ok in_dock "$name" "${3:-$name}" || return 1
    for _ in $(seq 40); do
      if opened "$name" "$not_pid"; then return 0; fi
      sleep 0.2
    done
  done
  return 1
}
or_open() { # NAME NOT_PID WHAT: that failed. Say what the Dock has, and open the app in another way, to go on.
  miss "$3"
  echo "      runs: $(in_app | tr '\n' ';')"
  "$probe" tree "$(dock)" 2>&1 | grep -i phux | sed 's/^/      the Dock shows: /' || true
  prefs read com.apple.dock persistent-apps 2>&1 | grep -i phux | sed 's/^/      the Dock keeps: /' || true
  /usr/bin/open "$apps/$1" || true
  until_ok opened "$1" "$2" || fail "$1 does not open at all"
}
login_items() { # What the system has of it, as far as it says so without a question.
  sudo -n /usr/bin/perl -e 'alarm 20; exec @ARGV' sfltool dumpbtm 2>/dev/null </dev/null |
    grep -iE "name: +phux|url:.*phux|identifier:.*sh\.phux\.blood" | sort -u | sed 's/^ */      login items: /' || true
}

# Before the update: as a person has it, open and in the Dock.
leads_to() { # NAME
  xcrun swiftc -O -swift-version 5 -o "$probe" "$here/mac-probe.swift"
  "$probe" trusted >/dev/null || fail "the probe may not control this Mac"
  "$probe" bookmark "$work/bookmark" "$apps/$1"
  # The only entry, and none for what was open last: an entry of an earlier proof has the same name.
  prefs write com.apple.dock show-recents -bool false
  prefs write com.apple.dock persistent-apps -array \
    "<dict><key>tile-data</key><dict><key>file-data</key><dict><key>_CFURLString</key><string>$apps/$1</string><key>_CFURLStringType</key><integer>0</integer></dict></dict></dict>"
  /usr/bin/killall Dock
  if from_dock "$1" 0; then ok "the entry in the Dock opens $1"; else or_open "$1" 0 "the Dock does not open $1"; fi
  until_ok shown || miss "$1 shows no window"
  "$probe" key "$open_pid" , cmd || true
  sleep 1
  "$probe" press "$open_pid" "Open at login" || echo "      its setting for the login was not found: no login item is shown"
  sleep 2
  login_items
}
# NAME WAS VERSION WHEN: what led to WAS leads to NAME, which is that version.
still_leads_to() {
  local was_pid=$open_pid said
  said="$(cd "$apps" && ls -d -- *.app)"
  if [ "$said" = "$1" ]; then ok "$4, one app is there, $1"; else miss "$4, the apps are: $(ls -A "$apps")"; fi
  [ "$(cat "$apps/$1/$build")" = "v$3" ] || fail "$4, $1 is $(cat "$apps/$1/$build")"
  if kill -0 "$was_pid" && shown; then ok "$4, the app that was open still is"; else miss "$4, the open app is gone or has no window"; fi
  said="$("$probe" bookmark "$work/bookmark" 2>&1 || true)"
  if [ "${said#/private}" = "${apps#/private}/$1" ]; then ok "$4, a bookmark of before leads to $1"; else miss "$4, the bookmark leads to $said"; fi
  login_items
  ends
  # The Dock goes on by the name that it read, until it starts again.
  if from_dock "$1" "$was_pid" "$2"; then ok "$4, the entry in the Dock opens $1"; else or_open "$1" "$was_pid" "$4, the entry in the Dock does not open $1"; fi
  until_ok shown || miss "$4, $1 shows no window"
  ends
  was_pid=$open_pid
  /usr/bin/killall Dock
  if from_dock "$1" "$was_pid" "$2"; then ok "$4, so does that of a Dock that starts again, as after a login"
  else or_open "$1" "$was_pid" "$4, the entry in a new Dock does not open $1"; fi
}
