#!/bin/sh
# What macOS writes down about phux Server.app, and what phux says, on a Mac that has never seen it: probe.sh PHUX
set -u
root=$(pwd); here=$(mktemp -d /tmp/pp.XXXX)
bash "$root/packaging/make-server-app.sh" "$1" "$here" 2.0.0 >/dev/null 2>&1 || exit 1
phux="$here/phux Server.app/Contents/MacOS/phux"
unset PHUX_SOCKET
export HOME="$here/home" PHUX_PROFILE=probe XDG_CONFIG_HOME="$here/home/c" XDG_DATA_HOME="$here/home/d" XDG_STATE_HOME="$here/home/s" XDG_CACHE_HOME="$here/home/k" SHELL=/bin/sh
mkdir -p "$HOME/c/phux"; cd "$here" || exit 1
rows() { echo "--- $1"; for db in "/Library/Application Support/com.apple.TCC/TCC.db" "/Users/runner/Library/Application Support/com.apple.TCC/TCC.db"; do sudo -n sqlite3 "$db" "select service,client,auth_value,auth_reason from access where client like '%phux%'"; done; }
"$phux" --version
rows "before anything"
"$phux" server --ensure >/dev/null; sleep 5; rows "5 s after the server began, and nobody asked"
"$phux" server permissions; sleep 5; rows "after: phux server permissions"
"$phux" doctor >/dev/null 2>&1; sleep 5; rows "after: phux doctor"
"$phux" spawn --app TextEdit; sleep 5; rows "after a tile of TextEdit was asked for"
sudo -n sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" "insert or replace into access (service,client,client_type,auth_value,auth_reason,auth_version,indirect_object_identifier,flags,last_modified) values ('kTCCServiceScreenCapture','sh.phux.server',0,2,4,1,'UNUSED',0,strftime('%s','now'))"
"$phux" server restart >/dev/null 2>&1; sleep 2
at=$("$phux" spawn --app TextEdit); echo "tile: $at"; sleep 3
give() { sudo -n sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" "insert or replace into access (service,client,client_type,auth_value,auth_reason,auth_version,indirect_object_identifier,flags,last_modified) values ('$1','sh.phux.server',0,2,4,1,'UNUSED',0,strftime('%s','now'))"; }
echo "what is in this file" >"$here/notes.txt"
open_it() { "$phux" spawn --app TextEdit -- "$here/notes.txt"; }
# What TextEdit really got, not what the command says.
types() {
    echo "--- $1 ($2)"
    "$phux" agent page type "$2" "W$3 " 2>&1; echo "type: exit $?"
    sleep 2
    "$phux" agent tree snapshot "$2" >"$here/tree" 2>&1; echo "tree: exit $?, $(wc -c <"$here/tree") bytes"
    grep -q "what is in this file" "$here/tree" && echo "READS: yes" || { echo "READS: no"; head -c 300 "$here/tree"; echo; }
    grep -q "W$3" "$here/tree" && echo "TYPED: yes" || echo "TYPED: no"
}
"$phux" rm --yes "$at" >/dev/null
old=$(open_it); sleep 3; types "no Accessibility" "$old" 1
give kTCCServicePostEvent; give kTCCServiceAccessibility
until "$phux" server permissions | grep "^Accessibility: *granted"; do sleep 1; give kTCCServiceAccessibility; done
soon=$(open_it); types "given, a new tile at once" "$soon" 2
types "given, the tile that was open before" "$old" 3
sleep 5; types "5 s later, the tile opened at once" "$soon" 4
new=$(open_it); sleep 3; types "a new tile now" "$new" 5
"$phux" server upgrade; echo "upgrade: exit $?"; sleep 3
types "after phux server upgrade, the tile from before the yes" "$old" 6
new=$(open_it); sleep 3; types "after the upgrade, a new tile" "$new" 7
"$phux" server stop --yes
