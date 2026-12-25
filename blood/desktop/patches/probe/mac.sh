#!/usr/bin/env bash
# Uses the probe on a Mac as a person does, and says which of phux's patches to `ui` work there.
# usage: mac.sh PROBE OUT_DIR
set -uo pipefail
probe=$1 out=$2
here="$(cd "$(dirname "$0")" && pwd)"
app="$out/Probe.app"
mkdir -p "$app/Contents/MacOS" "$out/a folder"
cp "$probe" "$app/Contents/MacOS/uiprobe"
cat >"$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>sh.phux.uiprobe</string>
<key>CFBundleName</key><string>Probe</string>
<key>CFBundleExecutable</key><string>uiprobe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.2.3</string>
<key>CFBundleURLTypes</key><array><dict><key>CFBundleURLName</key><string>phux</string>
<key>CFBundleURLSchemes</key><array><string>phux</string></array></dict></array>
<key>CFBundleDocumentTypes</key><array><dict><key>CFBundleTypeName</key><string>Folder</string>
<key>CFBundleTypeRole</key><string>Viewer</string><key>LSHandlerRank</key><string>Alternate</string>
<key>LSItemContentTypes</key><array><string>public.folder</string><string>public.data</string></array></dict></array>
<key>NSServices</key><array><dict><key>NSMessage</key><string>phuxService</string><key>NSPortName</key><string>Probe</string>
<key>NSUserData</key><string>tab-at-folder</string><key>NSSendFileTypes</key><array><string>public.folder</string></array>
<key>NSMenuItem</key><dict><key>default</key><string>Give the Probe a Folder</string></dict></dict></array>
</dict></plist>
PLIST
codesign --force --sign - "$app"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app"
/System/Library/CoreServices/pbs -flush
xcrun swiftc -swift-version 5 -o "$out/mac" "$here/mac.swift" || exit 1

log="$out/probe.log" failed=0 pid= since=1
said() { # TEXT: in the probe's log since the last act, within 5 seconds
  for _ in $(seq 25); do tail -n "+$since" "$log" | grep -F -- "$1" >/dev/null && return; sleep 0.2; done
  return 1
}
check() { # NAME TEXT...
  local name=$1 text
  shift
  for text in "$@"; do said "$text" || { echo "FAIL  $name: no '$text'"; failed=1; return; }; done
  echo "ok    $name"
}
act() { since=$(($(wc -l <"$log") + 1)); echo "-- $*" >>"$log"; "$out/mac" "$1" "$pid" "${@:2}" 2>&1 | tee -a "$log" | tail -40; }

# A link starts the app: it must hear of it although no window was there yet.
open --stdout "$log" --stderr "$log" -a "$app" "phux://at-launch/1"
check "the window opens" ready
pid="$(pgrep -nf "^$app/Contents/MacOS/uiprobe")"
sleep 2
check "a link that starts the app" 'phux://at-launch/1'
open -a "$app" "phux://running/2" && check "a link while it runs" 'phux://running/2'
open -a "$app" "$out/a folder" && check "a folder opened with it" "$out/a folder"
echo hello >"$out/a file.txt"
open -a "$app" "$out/a file.txt" && check "a file opened with it" "$out/a file.txt"
osascript -e 'tell application "System Events" to set frontmost of (first process whose unix id is '"$pid"') to true'
act mouse
check "every button, pressed and released" "down mods=0 high=0" "up mods=0 high=0" "down mods=0 high=1" "up mods=0 high=1" \
  "down mods=0 high=2" "up mods=0 high=2" "down mods=0 high=3" "up mods=0 high=3" "down mods=0 high=4" "up mods=0 high=4"
check "a right drag with Shift" "down mods=2 high=1" "move mods=2" "up mods=2 high=1"
check "scrolling, sideways too" "scroll mods=0"
# Ten seconds of changes, of which the window is in the Dock for a while.
act key u plain
check "a window that can be seen draws" "frame drawn"
act dock in
check "a window in the Dock draws nothing" "frame skipped"
since=$(($(wc -l <"$log") + 1))
sleep 2
if tail -n "+$since" "$log" | grep -q "frame drawn"; then echo "FAIL  it went on drawing in the Dock"; failed=1; fi
act dock out
check "it draws again when it is back" "frame drawn"
sleep 7
act key e option
act key e plain
check "a dead key" "ime text é"
act full in
check "full screen" "resize"
sleep 2
screencapture -x "$out/full.png"
act full out
check "and back" "resize"
sleep 2
act menus | tee "$out/menus.txt"
act key t
check "a menu command by its key" "tab.new"
act key b
check "a command in a menu the bar had" "view.sidebar"
act key return shift
check "a command of a submenu" "pane.zoom"
act drag "$out/a folder" "phux://dropped/3"
check "files and links dropped" "dropped $out/a folder" "dropped phux://dropped/3"
act drag "some text"
check "text dropped" "dropped text some text"
# The released app has a "New phux Tab at Folder" of its own, and the system would take that one.
act service "Give the Probe a Folder" "$out/a folder"
check "a Services entry" "tab-at-folder"
act tree
check "a button in groups that carry nothing" "found AXButton 'Press me' alone=false"
check "groups without a name that carry something" "found AXStaticText 'in a chosen group' alone=true in AXGroup" \
  "found AXStaticText 'takes input' alone=true in AXGroup"
act press "Press me"
check "a button pressed by a screen reader" "pressed 1"
since=1
check "the Dock's menu and the icon are taken" "outside of the window true"
check "the system says whether it opens at login" "AppEvent.Login { state: AtLogin."
osascript -e 'tell application "Finder" to activate'
act dockmenu Probe work
check "an entry of the Dock's menu" "dock.work"
sleep 1
act front
check "which brings the app to the front" "front true"
osascript -e 'tell application "Finder" to activate'
act iconmenu "Show Probe"
check "the icon says what waits" "3 waiting"
check "an entry of its menu" "icon.show"
sleep 1
act front
check "which does so too" "front true"
act dock in
sleep 1
act iconmenu "Show Probe"
sleep 1
act away
check "and brings back a window from the Dock" "away 0"
act key l plain
check "it can be made to open at login" "AppEvent.Login { state: AtLogin.On"
act key k plain
check "and no longer" "AppEvent.Login { state: AtLogin.Off"
act key o plain
sleep 2
act key escape plain
check "a file dialog, closed" "AppEvent.Chosen { request: pick, items: [] }"
check "the window has the keys again" "focus mods=0"
sleep 1
touch /tmp/aaa-probe.txt # the first in the folder
act key o plain
check "a second file dialog" "asked ok=true"
sleep 2
act key right plain
sleep 1
screencapture -x "$out/dialog.png"
act key return plain
check "a file picked in it" "/tmp/aaa-probe.txt"
sleep 1
# GitHub's runners have what shows notices switched off.
if ! pgrep -x NotificationCenter >/dev/null; then
  launchctl enable "gui/$(id -u)/com.apple.notificationcenterui.agent"
  launchctl bootstrap "gui/$(id -u)" /System/Library/LaunchAgents/com.apple.notificationcenterui.plist
  sleep 3
fi
# The system asks the person first.
act key n plain
check "a notice is handed to the system" "asked ok=true"
sleep 3
screencapture -x "$out/notice-asks.png"
act notice Allow
# It stays for five seconds, so its button is pressed as soon as it is there.
act notice Approve "Approve <it>?"
check "a notice is shown" "shown Approve <it>?"
check "a button of it, pressed" "button: yes"
screencapture -x "$out/screen.png"
kill "$pid"
echo "--- the probe said"
grep -v "^move\|^resize" "$log"
exit "$failed"
