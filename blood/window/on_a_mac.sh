#!/bin/sh
# What only a Mac can show of its windows: sh blood/window/on_a_mac.sh [--throwaway] PHUX [NEXT]. It wants a
# PHUX_PROFILE of its own, and opens TextEdit on the screen. With NEXT, a release if PHUX is one, its
# server is upgraded to that, and else to itself. macOS gives Screen Recording and Accessibility to the program that is
# responsible for a process, and that has to be phux Server.app, as it is today, or everybody is asked again.
set -u
umask 022
: "${PHUX_PROFILE:?}"
throwaway=
if [ "$1" = --throwaway ]; then
    if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
        echo "--throwaway changes what this Mac allows: only on a runner of GitHub" >&2
        exit 2
    fi
    throwaway=1
    shift
fi
root=$(cd "$(dirname "$0")/../.." && pwd)
here=$(mktemp -d /tmp/pw.XXXX)
echo "in $here"
bash "$root/packaging/make-server-app.sh" "$1" "$here" 2.0.0 || exit 1
app="$here/phux Server.app"
phux="$app/Contents/MacOS/phux"
unset PHUX_SOCKET PHUX_TERMINAL_ID PHUX_TERMINAL_SERVER PHUX_CREATOR_SERVER
login=$HOME
HOME=$here/home
export HOME XDG_CONFIG_HOME="$HOME/c" XDG_DATA_HOME="$HOME/d" XDG_STATE_HOME="$HOME/s" XDG_CACHE_HOME="$HOME/k" SHELL=/bin/sh
mkdir -p "$HOME/c/phux"
printf '[defaults]\nshell = "/bin/sh"\n' >"$HOME/c/phux/config.toml"
cd "$here" || exit 1
failed=0
said() { if [ "$1" = 0 ]; then echo "ok: $2"; else echo "NOT: $2"; failed=1; fi; }
# Tries for twenty seconds.
check() {
    what=$1 tries=0
    shift
    until "$@" >"$here/out" 2>&1; do
        tries=$((tries + 1))
        if [ "$tries" -ge 100 ]; then said 1 "$what"; tail -n 15 "$here/out"; return; fi
        sleep 0.2
    done
    said 0 "$what"
}
has() {
    word=$1
    shift
    "$@" >"$here/said" 2>&1
    cat "$here/said"
    grep -q -- "$word" "$here/said"
}
none() { ! "$@"; }
# Where a program of this test fell, if it did.
fell() {
    for one in "$login"/Library/Logs/DiagnosticReports/phux*; do [ ! "$one" -nt "$plist" ] || { echo "--- $one"; grep -E '"(type|signal|symbol|imageName)"|termination' "$one" | head -n 60; }; done
}
answers() { "$phux" ls; }

# As the service runs it: launchd starts the program in the app, so nothing else is responsible for it.
label=com.phux.server.$PHUX_PROFILE
job=gui/$(id -u)/$label
plist=$here/$label.plist
/usr/libexec/PlistBuddy -c "Add :Label string $label" -c "Add :RunAtLoad bool true" -c "Add :ProgramArguments array" \
    -c "Add :ProgramArguments:0 string $phux" -c "Add :ProgramArguments:1 string server" -c "Add :StandardErrorPath string $here/log" \
    -c "Add :EnvironmentVariables dict" "$plist" >/dev/null
for name in HOME PHUX_PROFILE XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME SHELL; do
    /usr/libexec/PlistBuddy -c "Add :EnvironmentVariables:$name string $(printenv "$name")" "$plist"
done
trap 'launchctl bootout "$job" 2>/dev/null' EXIT
launchctl bootstrap "gui/$(id -u)" "$plist"
check "the server in phux Server.app answers" answers

record() { "$phux" resource show "$1" --json; }
# The helper of a tile, and the program that macOS counts it as.
helper() { ps -axo pid=,args= | awk -v app="$app" 'index($0, app) && /--holds/ { print $1; exit }'; }
helper_runs() { [ -n "$(helper)" ]; }
counted() { sudo -n launchctl procinfo "$1" 2>/dev/null | grep -i responsible; }

at=$("$phux" spawn --app TextEdit 2>"$here/refused")
if ! "$phux" server permissions >"$here/allowed" 2>&1; then cat "$here/allowed"; fi
cat "$here/allowed"
if [ "$throwaway" = 1 ]; then
    check "without a permission the tile says which" has "Screen & System Audio Recording" cat "$here/refused" "$here/log"
    # Only on a machine that is thrown away. Nobody is there to switch it on, and it is given to phux Server.app alone: what is
    # counted as another program stays without.
    for service in kTCCServiceScreenCapture kTCCServiceAccessibility kTCCServicePostEvent; do
        sudo -n sqlite3 '/Library/Application Support/com.apple.TCC/TCC.db' "insert or replace into access (service,client,client_type,auth_value,auth_reason,auth_version,indirect_object_identifier,flags,last_modified) values ('$service','sh.phux.server',0,2,4,1,'UNUSED',0,strftime('%s','now'))"
        said $? "this machine gives $service to sh.phux.server"
    done
fi

echo "what is in this file" >"$here/notes.txt"
opens() { "$phux" spawn --app TextEdit -- "$here/notes.txt" 2>"$here/refused"; }
at=$(opens)
opened=$?
# The server in Rust asks macOS only once, and has to start again to hear that it may.
if [ "$opened" != 0 ] && [ -n "${2:-}" ] && grep -q "see its screen" "$here/refused"; then
    launchctl kickstart -k "$job"
    check "the server answers once it was started again" answers
    at=$(opens)
    opened=$?
fi
cat "$here/refused"
said "$opened" "TextEdit is a tile ($at)"
one=$(helper)
[ -n "$one" ] && echo "its helper is $one" && counted "$one"
counted "$one" >"$here/counted"
grep -q "phux Server.app" "$here/counted"
said $? "macOS counts the helper as phux Server.app"
pictured() { "$phux" agent surface snapshot "$at" --out "$here/picture" && [ "$(wc -c <"$here/picture")" -gt 4000 ] && sips -g pixelWidth "$here/picture"; }
check "its picture comes" pictured
ls -l "$here/picture"
check "its tree has what is in the file" has "what is in this file" "$phux" agent tree snapshot "$at"
front() { lsappinfo info -only name "$(lsappinfo front)"; }
echo "before it is typed in front: $(front)"
# With a capital: macOS makes one of the first letter otherwise, sometimes before it is looked at.
"$phux" agent page type "$at" "Typed from phux "
said $? "it takes what is typed"
check "and shows it" has "Typed from phux" "$phux" agent tree snapshot "$at"
helper_runs
said $? "the helper goes on"

# A window that is open goes on over an upgrade.
edits() { pgrep -x TextEdit; }
is_still() { [ -n "$1" ] && [ "$1" = "$2" ]; }
served() { launchctl print "$job" | awk '$1 == "pid" { print $3; exit }'; }
if [ -n "${2:-}" ]; then
    mkdir "$here/next"
    bash "$root/packaging/make-server-app.sh" "$2" "$here/next" 2.0.1 || exit 1
    mv "$app" "$here/was.app" && mv "$here/next/phux Server.app" "$app"
fi
before=$(edits) server=$(served)
check "a picture before the upgrade" pictured
cp "$here/picture" "$here/old"
"$phux" upgrade
said $? "an upgrade${2:+ to the other phux}"
check "the server answers after it" answers
is_still "$server" "$(served)"
said $? "it is the same process for launchd"
is_still "$before" "$(edits)"
said $? "TextEdit is the one that was open"
types() { "$phux" agent page type "$at" "and after the upgrade "; }
check "it takes what is typed after the upgrade" types
check "and shows it" has "Typed from phux.*and after the upgrade" "$phux" agent tree snapshot "$at"
drawn() { pictured && ! cmp -s "$here/picture" "$here/old"; }
check "and it is drawn again" drawn
check "a helper runs after it" helper_runs
one=$(helper)
counted "$one" >"$here/counted"
grep -q "phux Server.app" "$here/counted"
said $? "which macOS counts as phux Server.app too"
"$phux" agent page key "$at" Meta+a
"$phux" agent page key "$at" Meta+c
copied() { has "Typed from phux" "$phux" agent page copy "$at"; }
sleep 1
# A program takes no keys while macOS asks something in front of it, and nobody is here to answer.
if front | grep -q UserNotificationCenter && ! copied; then
    echo "not shown here: what it copies comes back, as macOS asks something in front of it"
else
    check "what it copies comes back" copied
fi

# What its helper complained of, with the way that brought TextEdit to the front, and which program is in front.
cat "$(ps -o args= -p "$one" | sed 's/.* --holds //')/log"
front

check "TextEdit runs" edits
kill -9 "$one"
said $? "the helper is killed"
check "it ends with a helper that is killed" none edits
check "and the tile says so" has '"ended"' record "$at"
# macOS may start a program after its tile is gone. It has to end then too.
"$phux" spawn --app TextEdit >"$here/late" 2>&1 &
check "the helper of another tile runs" helper_runs
kill -9 "$(helper)"
sleep 5
starter() { ps -axo args= | awk -v app="$app" 'index($0, app) && / --starts$/ { found = 1 } END { exit !found }'; }
check "what started its TextEdit ends" none starter
check "and no TextEdit stays" none edits
"$phux" relaunch "$at" >/dev/null
said $? "it is run again"
check "and its picture comes" pictured
one=$(helper)
kill -STOP "$one"
kill -9 "$(ps -o ppid= -p "$one" | tr -d " ")"
said $? "who started the helper is killed while the helper stands still"
gone() { ! kill -0 "$1" 2>/dev/null; }
check "and the helper ends too" gone "$one"
check "with its TextEdit" none edits

# A program that has no window for long after it was started. Its tile waits for it.
mkdir -p "$here/Late.app/Contents/MacOS"
cat >"$here/late.swift" <<'SWIFT'
import AppKit
sleep(30)
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 500, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
window.title = "Late"
let text = NSTextField(labelWithString: "here at last")
text.frame = NSRect(x: 20, y: 120, width: 400, height: 40)
window.contentView!.addSubview(text)
window.makeKeyAndOrderFront(nil)
app.run()
SWIFT
/usr/libexec/PlistBuddy -c "Add :CFBundleExecutable string late" -c "Add :CFBundleIdentifier string sh.phux.late" \
    -c "Add :CFBundleName string Late" -c "Add :CFBundlePackageType string APPL" "$here/Late.app/Contents/Info.plist" >/dev/null
if xcrun swiftc -o "$here/Late.app/Contents/MacOS/late" "$here/late.swift" 2>"$here/out"; then
    "$phux" spawn --app "$here/Late.app" >"$here/at" 2>"$here/refused" &
    sleep 20
    helper_runs
    said $? "the tile of a program without a window yet is there after 20 s"
    wait $!
    said $? "a program that starts late is a tile"
    at=$(cat "$here/at")
    cat "$here/refused"
    check "its window comes when it has one" has "here at last" "$phux" agent tree snapshot "$at"
    check "and its picture" pictured
    "$phux" kill --yes "$at" >/dev/null
    late() { pgrep -f "$here/Late.app"; }
    check "and it ends with its tile" none late
else
    echo "not tried: a program that starts late, as nothing here compiles one"
    cat "$here/out"
fi

screen=$("$phux" spawn --window screen)
said $? "the screen is a tile ($screen)"
at=$screen
check "its picture comes too" pictured
launchctl bootout "$job"
check "nothing of it outlasts the server" none helper_runs
HOME=$login
if [ "$failed" = 0 ]; then echo "all went well"; rm -rf "$here"; else echo "--- the log"; tail -n 60 "$here/log"; fell; exit 1; fi
