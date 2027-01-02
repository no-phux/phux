#!/bin/sh
# What only a Mac can show of its windows: sh blood/window/on_a_mac.sh [--throwaway] PHUX. It wants a
# PHUX_PROFILE of its own, and opens TextEdit on the screen. macOS gives Screen Recording and Accessibility to the program that is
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
    allows() { sudo -n sqlite3 '/Library/Application Support/com.apple.TCC/TCC.db' "insert or replace into access (service,client,client_type,auth_value,auth_reason,auth_version,indirect_object_identifier,flags,last_modified) values ('$1','sh.phux.server',0,2,4,1,'UNUSED',0,strftime('%s','now'))"; }
    allows kTCCServiceScreenCapture && allows kTCCServicePostEvent
    said $? "this machine gives Screen Recording and keys to sh.phux.server"
    # macOS may write a no of its own after it was asked, so this is given until phux hears of it.
    may_type() { allows kTCCServiceAccessibility && "$phux" server permissions | grep "^Accessibility: *granted"; }
    check "and Accessibility, and the server that runs knows it" may_type
fi

echo "what is in this file" >"$here/notes.txt"
# macOS tells a helper that asked too early the same no for as long as it lives. So this does what phux tells people then: it opens
# the tile again.
opened=0
opens_again() {
    [ "$opened" = 0 ] || "$phux" rm --yes "$at"
    opened=$((opened + 1))
    at=$("$phux" spawn --app TextEdit -- "$here/notes.txt") || return
    sleep 3
    ! "$phux" agent tree snapshot "$at" 2>&1 | grep "does not let phux"
}
check "TextEdit is a tile, and this Mac lets phux use it" opens_again
echo "it is $at, opened $opened times"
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

edits() { pgrep -x TextEdit; }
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

screen=$("$phux" spawn --window screen)
said $? "the screen is a tile ($screen)"
at=$screen
check "its picture comes too" pictured
launchctl bootout "$job"
check "nothing of it outlasts the server" none helper_runs

# The same for a server that nobody installed: `phux` starts it here, where another program is charged for what a command does.
check "a server starts for a command" "$phux" server --ensure
"$phux" server permissions --json >"$here/allowed"
cat "$here/allowed"
server=$("$phux" status --json | plutil -extract pid raw -)
counted "$server" >"$here/counted"
cat "$here/counted"
grep -q "phux Server.app" "$here/counted"
said $? "macOS counts it as phux Server.app and not as what started it"
plutil -extract responsible_path raw - <"$here/allowed" | grep -q "phux Server.app$"
said $? "and it says so"
none grep -q '"unknown"' "$here/allowed"
said $? "it knows what this Mac allows"
if [ "$throwaway" = 1 ]; then
    [ "$(grep -o '"granted"' "$here/allowed" | wc -l)" -ge 2 ]
    said $? "and has what phux Server.app was given"
    at=$("$phux" spawn --app TextEdit -- "$here/notes.txt")
    said $? "TextEdit is a tile of this server too"
    check "with its picture" pictured
fi
"$phux" server stop --yes
said $? "it stops"
HOME=$login
if [ "$failed" = 0 ]; then echo "all went well"; rm -rf "$here"; else echo "--- the log"; tail -n 60 "$here/log"; fell; exit 1; fi
