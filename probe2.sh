#!/bin/sh
# probe2.sh PHUX service|command: who started the server, and does a yes for Accessibility reach it?
set -u
root=$(pwd); how=$2; here=$(mktemp -d /tmp/pp.XXXX)
bash "$root/packaging/make-server-app.sh" "$1" "$here" 2.0.0 >/dev/null 2>&1 || exit 1
phux="$here/phux Server.app/Contents/MacOS/phux"
unset PHUX_SOCKET
export HOME="$here/home" PHUX_PROFILE=probe XDG_CONFIG_HOME="$here/home/c" XDG_DATA_HOME="$here/home/d" XDG_STATE_HOME="$here/home/s" XDG_CACHE_HOME="$here/home/k" SHELL=/bin/sh
mkdir -p "$HOME/c/phux"; cd "$here" || exit 1
"$phux" --version; echo "started by a $how"
label=com.phux.server.probe; job=gui/$(id -u)/$label; plist=$here/$label.plist
if [ "$how" = service ]; then
    /usr/libexec/PlistBuddy -c "Add :Label string $label" -c "Add :RunAtLoad bool true" -c "Add :ProgramArguments array" -c "Add :ProgramArguments:0 string $phux" -c "Add :ProgramArguments:1 string server" -c "Add :StandardErrorPath string $here/log" -c "Add :EnvironmentVariables dict" "$plist" >/dev/null
    for name in HOME PHUX_PROFILE XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME SHELL; do /usr/libexec/PlistBuddy -c "Add :EnvironmentVariables:$name string $(printenv "$name")" "$plist"; done
    launchctl bootstrap "gui/$(id -u)" "$plist"
else
    "$phux" server --ensure >/dev/null
fi
sleep 5
rows() { sudo -n sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" "select service,client,client_type,auth_value,auth_reason,csreq is null from access where client like '%phux%'"; }
give() { sudo -n sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" "insert or replace into access (service,client,client_type,auth_value,auth_reason,auth_version,indirect_object_identifier,flags,last_modified) values ('$1','sh.phux.server',0,2,4,1,'UNUSED',0,strftime('%s','now'))"; }
echo "what is in this file" >"$here/notes.txt"
n=0
tries() {
    n=$((n + 1)); at=$("$phux" spawn --app TextEdit -- "$here/notes.txt" 2>&1); sleep 4
    "$phux" agent page type "$at" "W$n " >/dev/null 2>&1; typed=$?; sleep 2
    "$phux" agent tree snapshot "$at" >"$here/tree" 2>&1
    grep -q "what is in this file" "$here/tree" && reads=yes || reads=no
    grep -q "W$n" "$here/tree" && shows=yes || shows=no
    echo "$1: $at READS $reads, type exit $typed, TYPED $shows, says $("$phux" server permissions | grep '^Acc')"
    for one in $(ps -axo pid=,args= | awk -v app="phux Server.app" 'index($0, app) && /--holds/ { print $1 }'); do
        echo "    helper $one, its parent $(ps -o ppid= -p "$one"): $(sudo -n launchctl procinfo "$one" 2>/dev/null | grep -i 'responsible p' | tr '\n' ' ')"
    done
    "$phux" rm --yes "$at" >/dev/null 2>&1
}
pid() { pgrep -f "phux Server.app/Contents/MacOS/phux server" | tr '\n' ' '; }
echo "servers: $(pid)"; rows
"$phux" spawn --app TextEdit 2>&1 | head -1 | cut -c1-120
for round in 1 2 3 4; do
    give kTCCServiceScreenCapture; give kTCCServicePostEvent; give kTCCServiceAccessibility; sleep 5
    echo "round $round: $(rows | tr '\n' ' ')"
    [ "$(rows | grep -c '|0|2|4|')" = 3 ] && break
done
tries "after the yes, 1"; tries "after the yes, 2"; sleep 20; tries "after the yes, 3"
echo "servers: $(pid)"; rows
"$phux" upgrade; sleep 3; tries "after phux upgrade"; echo "servers: $(pid)"
if [ "$how" = service ]; then launchctl kickstart -k "$job"; sleep 5; else "$phux" server restart >/dev/null 2>&1; sleep 3; fi
tries "after the server began anew, 1"; tries "after the server began anew, 2"; echo "servers: $(pid)"; rows
if [ "$how" = service ]; then launchctl bootout "$job"; else "$phux" server stop --yes; fi
