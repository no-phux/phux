# shellcheck shell=bash disable=SC2154
# On a Mac: what a person made of the app that they have still leads to it after an update, and after the way back. That
# is an entry in the Dock, a bookmark as other apps and the login items keep one, and the app itself, which is open.
# Sourced by stable-update.sh, from whose FROM it starts. It changes the Dock of whoever runs it, so only for CI.
probe="$work/mac-probe"
apps="$work/apps"
open_pid=
in_app() { /bin/ps -axo pid=,comm= | sed -nE "s|^ *([0-9]+) $apps/(.*)/$program\$|\1 \2|p"; }
opened() { # NAME [NOT_PID]: it runs by that name
  local found
  found="$(in_app | awk -v name="$1" -v not="${2:-0}" '{ pid = $1; sub(/^[0-9]+ /, ""); if ($0 == name && pid != not) print pid }' | head -1)"
  [ -n "$found" ] && open_pid=$found
}
shown() { "$probe" windows "$open_pid" >/dev/null; }
ends() { # the open app, which may ask first
  kill "$open_pid"
  until_ok bash -c '! kill -0 "$1" 2>/dev/null' _ "$open_pid" || fail "the app does not end"
}
dock() { /usr/bin/pgrep -x Dock | head -1; }
in_dock() { "$probe" press "$(dock)" "${1%.app}" 2>/dev/null; }
only() { # NAME: one app is there
  [ "$(cd "$apps" && ls -d -- *.app)" = "$1" ] || fail "the apps are: $(ls -A "$apps")"
}
login_items() { # What the system has of it. It wants a password elsewhere.
  sudo -n sfltool dumpbtm 2>/dev/null | grep -iE "name: +phux|url:.*phux|identifier:.*sh\.phux\.blood" | sort -u | sed 's/^ */      login items: /' || true
}

# Before the update: as a person has it, open and in the Dock.
leads_to() { # NAME
  xcrun swiftc -O -swift-version 5 -o "$probe" "$here/mac-probe.swift"
  "$probe" trusted >/dev/null || fail "the probe may not control this Mac"
  "$probe" bookmark "$work/bookmark" "$apps/$1"
  /usr/bin/defaults write com.apple.dock persistent-apps -array-add \
    "<dict><key>tile-data</key><dict><key>file-data</key><dict><key>_CFURLString</key><string>$apps/$1</string><key>_CFURLStringType</key><integer>0</integer></dict></dict></dict>"
  /usr/bin/killall Dock
  until_ok in_dock "$1" || fail "the Dock does not open $1"
  until_ok opened "$1" || fail "$1 does not open from the Dock"
  until_ok shown || fail "$1 shows no window"
  "$probe" key "$open_pid" , cmd
  sleep 1
  "$probe" press "$open_pid" "Open at login" || echo "      its setting for the login was not found: no login item is shown"
  sleep 2
  login_items
  echo "ok    $1 is open, from its entry in the Dock"
}
# NAME WAS VERSION WHEN: what led to WAS leads to NAME, which is that version.
still_leads_to() {
  local was_pid=$open_pid said
  only "$1"
  [ "$(cat "$apps/$1/$build")" = "v$3" ] || fail "$4, $1 is $(cat "$apps/$1/$build")"
  kill -0 "$was_pid" || fail "$4, the open app is gone"
  shown || fail "$4, the open app has no window"
  echo "ok    $4, the app that was open still is"
  said="$("$probe" bookmark "$work/bookmark")"
  [ "${said#/private}" = "${apps#/private}/$1" ] || fail "$4, the bookmark leads to $said"
  echo "ok    $4, a bookmark of $2 leads to $1"
  login_items
  ends
  # The Dock goes on by the name that it read, until it starts again.
  in_dock "$2" || in_dock "$1" || fail "$4, the Dock has no entry of it"
  until_ok opened "$1" "$was_pid" || fail "$4, the entry in the Dock does not open $1: $(in_app)"
  until_ok shown || fail "$4, $1 shows no window"
  echo "ok    $4, the entry in the Dock opens $1"
  /usr/bin/killall Dock
  ends
  was_pid=$open_pid
  until_ok in_dock "$1" || in_dock "$2" || fail "$4, a new Dock has no entry of it"
  until_ok opened "$1" "$was_pid" || fail "$4, the entry in a new Dock does not open $1: $(in_app)"
  echo "ok    $4, so does that of a Dock that starts again, as after a login"
}
