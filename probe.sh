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
types() { echo "--- $1"; "$phux" agent page key "$2" Meta+a 2>&1; echo "key: exit $?"; "$phux" server permissions | grep Accessibility; rows "the list"; }
types "no Accessibility" "$at"
give kTCCServiceAccessibility; give kTCCServicePostEvent
types "given in the list, same server, same tile" "$at"
new=$("$phux" spawn --app TextEdit); sleep 3; types "same server, new tile" "$new"
sudo -n launchctl kickstart -k system/com.apple.tccd; echo "tccd begins anew: exit $?"; sleep 2
types "after tccd began anew, same server, same tile" "$new"
new=$("$phux" spawn --app TextEdit); sleep 3; types "after tccd began anew, same server, new tile" "$new"
give kTCCServiceAccessibility; "$phux" server restart; sleep 2
new=$("$phux" spawn --app TextEdit); sleep 3; types "after phux server restart, new tile" "$new"
"$phux" server stop --yes
