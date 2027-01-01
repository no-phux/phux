#!/bin/sh
# Lease a throwaway macOS VM as a linked computer of this phux
# (docs/macos-leases.md).
#
#   scripts/macos-lease.sh base     # once: vanilla image with SIP off
#   scripts/macos-lease.sh golden   # after a release: phux + capture grants
#   scripts/macos-lease.sh run [--dir PATH] [--name NAME]
#
# `run` clones the golden image, boots it with PATH shared at
# "/Volumes/My Shared Files/work", links it to this phux as NAME, and keeps
# it until this script ends (Ctrl-C, or the pane closing): then the link
# and the clone are removed. One VM at a time, never while a CI job
# runs here: every subcommand waits for both.
set -eu
# A pane's PATH may lack where tart and phux are usually installed.
PATH=$PATH:$HOME/.local/bin:$HOME/Applications/tart.app/Contents/MacOS:/opt/homebrew/bin

VANILLA=ghcr.io/cirruslabs/macos-tahoe-vanilla:latest
BASE=phux-lease-base
GOLDEN=phux-lease-golden
HUB_PORT=${LEASE_HUB_PORT:-8788}
PHUX=${LEASE_PHUX:-phux}

say() { printf 'macos-lease: %s\n' "$*" >&2; }
die() {
	say "$*"
	exit 1
}

for tool in tart ssh; do
	command -v "$tool" >/dev/null || die "needs $tool on PATH"
done

ASKPASS=$(mktemp -t macos-lease-askpass)
printf '#!/bin/sh\necho admin\n' >"$ASKPASS"
chmod 700 "$ASKPASS"
trap 'rm -f "$ASKPASS"' EXIT

# Run a command in the guest at $IP as admin (the image's password).
guest() {
	SSH_ASKPASS=$ASKPASS SSH_ASKPASS_REQUIRE=force DISPLAY=:0 ssh \
		-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
		-o LogLevel=ERROR -o ConnectTimeout=5 "admin@$IP" "$@"
}

# Wait until no CI job runs here and no other tart VM is up.
wait_idle() {
	said=
	while pgrep -x Runner.Worker >/dev/null || tart list | grep -q ' running'; do
		[ -n "$said" ] || say "waiting: a CI job or another VM is running on this host"
		said=1
		sleep 30
	done
}

# Boot VM $1 headless (extra args after it) and wait for its ssh.
boot() {
	name=$1
	shift
	tart run "$name" --no-graphics "$@" >"${TMPDIR:-/tmp}/macos-lease-$name.log" 2>&1 &
	TART_PID=$!
	IP=$(tart ip "$name" --wait 180) || die "$name got no address"
	tries=0
	until guest true 2>/dev/null; do
		tries=$((tries + 1))
		[ "$tries" -lt 60 ] || die "$name never answered ssh at $IP"
		sleep 3
	done
}

# Shut VM $1 down cleanly (killing guest processes crashes tart).
halt() {
	guest 'sudo shutdown -h now' >/dev/null 2>&1 || true
	tries=0
	until tart list | grep -E "[[:space:]]$1[[:space:]].*stopped" >/dev/null; do
		tries=$((tries + 1))
		if [ "$tries" -gt 60 ]; then
			tart stop "$1" || true
			break
		fi
		sleep 2
	done
}

exists() { tart list | grep -qE "[[:space:]]$1[[:space:]]"; }

# Turn SIP off in a clone of the vanilla image, from recoveryOS over VNC.
# The clicks follow Tahoe's recovery screens at the 1024x768 capture size.
cmd_base() {
	command -v vncdo >/dev/null || die "needs vncdo (uv tool install vncdotool)"
	exists "$BASE" && die "$BASE exists; delete it first to rebuild"
	wait_idle
	tart clone "$VANILLA" "$BASE-wip"
	log=${TMPDIR:-/tmp}/macos-lease-recovery.log
	tart run "$BASE-wip" --recovery --no-graphics --vnc-experimental >"$log" 2>&1 &
	sleep 15
	url=$(sed -n 's/.*\(vnc:[^ ]*\).*/\1/p' "$log" | head -1)
	pass=$(printf '%s' "$url" | sed 's|vnc://:\([^@]*\)@.*|\1|')
	port=$(printf '%s' "$url" | sed 's|.*:\([0-9]*\)$|\1|')
	[ -n "$port" ] || die "no VNC address in $log"
	vnc() { vncdo -s "127.0.0.1::$port" -p "$pass" "$@" 2>/dev/null; }
	sleep 30
	vnc move 624 337 click 1 # Options
	sleep 2
	vnc move 623 465 click 1 # Continue
	sleep 30
	vnc move 243 14 click 1 # Utilities
	sleep 2
	vnc move 248 96 click 1 # Terminal
	sleep 5
	vnc type "csrutil disable" key enter
	sleep 4
	vnc type y key enter
	sleep 2
	vnc type admin key enter
	sleep 2
	vnc type admin key enter
	sleep 8
	vnc type "shutdown -h now" key enter
	until tart list | grep -E "[[:space:]]$BASE-wip[[:space:]].*stopped" >/dev/null; do sleep 3; done
	boot "$BASE-wip"
	guest csrutil status | grep -q disabled || die "SIP is still on in $BASE-wip; finish it by hand over VNC"
	halt "$BASE-wip"
	tart rename "$BASE-wip" "$BASE"
	say "$BASE is ready"
}

# The grants the guest's phux Server needs to mirror and drive apps.
GRANTS="kTCCServiceScreenCapture kTCCServiceAccessibility kTCCServicePostEvent"

cmd_golden() {
	exists "$BASE" || die "no $BASE; run \`$0 base\` first"
	wait_idle
	exists "$GOLDEN-wip" && tart delete "$GOLDEN-wip"
	tart clone "$BASE" "$GOLDEN-wip"
	boot "$GOLDEN-wip"
	say "installing phux in the guest"
	guest 'curl -fsSL https://phux.sh/install | sh -s -- --no-modify-path >/dev/null'
	guest '.local/bin/phux service install >/dev/null'
	db='/Library/Application Support/com.apple.TCC/TCC.db'
	for service in $GRANTS; do
		guest "sudo sqlite3 '$db' \"insert or replace into access (service,client,client_type,auth_value,auth_reason,auth_version,indirect_object_identifier,flags,last_modified) values ('$service','sh.phux.server',0,2,4,1,'UNUSED',0,strftime('%s','now'))\""
	done
	# A lease is driven, never left idle: no sleep, screensaver or lock.
	guest 'sudo pmset -a sleep 0 displaysleep 0 disksleep 0 >/dev/null; defaults -currentHost write com.apple.screensaver idleTime 0'
	guest '.local/bin/phux server permissions' >&2 || true
	halt "$GOLDEN-wip"
	exists "$GOLDEN" && tart delete "$GOLDEN"
	tart rename "$GOLDEN-wip" "$GOLDEN"
	say "$GOLDEN is ready"
}

NAME=
cleanup() {
	trap - EXIT HUP INT TERM
	[ -n "$NAME" ] || return 0
	say "ending lease $NAME"
	"$PHUX" host rm --role satellite "$NAME" >/dev/null 2>&1 || true
	# A closing pane allows only a moment, and the clone is thrown away:
	# stop it hard rather than shut the guest down.
	tart stop --timeout 1 "$NAME" >/dev/null 2>&1 || true
	tart delete "$NAME" 2>/dev/null || true
	rm -f "$ASKPASS"
}

cmd_run() {
	dir=$PWD
	name=mac-lease-$(date +%H%M%S)
	while [ $# -gt 0 ]; do
		case $1 in
		--dir)
			dir=$2
			shift 2
			;;
		--name)
			name=$2
			shift 2
			;;
		*) die "unknown argument $1" ;;
		esac
	done
	exists "$GOLDEN" || die "no $GOLDEN; run \`$0 golden\` first"
	exists "$name" && die "$name exists; a lease is a new machine"
	wait_idle
	NAME=$name
	trap cleanup EXIT
	trap 'exit 130' HUP INT TERM
	tart clone "$GOLDEN" "$NAME"
	say "booting $NAME"
	boot "$NAME" --dir="work:$dir"
	gateway=$(guest "route -n get default | sed -n 's/.*gateway: //p'")
	code=$("$PHUX" host ticket "$NAME" --hub "$gateway:$HUB_PORT" --json |
		sed -n 's/.*"join_code": *"\([^"]*\)".*/\1/p')
	[ -n "$code" ] || die "the hub minted no join code"
	# The guest's server starts with the auto-login, after ssh is up.
	tries=0
	until guest 'launchctl list com.phux.server 2>/dev/null | grep -q PID'; do
		tries=$((tries + 1))
		[ "$tries" -lt 40 ] || die "the phux server in $NAME never started"
		sleep 3
	done
	printf '%s\n' "$code" | guest '.local/bin/phux host join - >/dev/null'
	tries=0
	until "$PHUX" ls "$NAME" >/dev/null 2>&1; do
		tries=$((tries + 1))
		[ "$tries" -lt 40 ] || die "$NAME joined but phux cannot reach it"
		sleep 3
	done
	# A tile opens beside another one, so there is one.
	at=$(guest ".local/bin/phux new --json -s work" |
		sed -n "s/.*\"terminal_id\": *\([0-9]*\).*/\1/p" | head -1)
	[ -n "$at" ] || die "no terminal opens in $NAME"
	say "ready: $NAME (shared dir at \"/Volumes/My Shared Files/work\")"
	say "  phux spawn --target $NAME/@$at --app APP"
	say "  phux spawn --target $NAME/@$at -- CMD"
	printf "%s\n" "$NAME/@$at"
	wait "$TART_PID" || true
}

case ${1:-} in
base) cmd_base ;;
golden) cmd_golden ;;
run)
	shift
	cmd_run "$@"
	;;
*) die "usage: $0 base | golden | run [--dir PATH] [--name NAME]" ;;
esac
