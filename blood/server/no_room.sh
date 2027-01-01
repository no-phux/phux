#!/bin/sh
# What has to hold where the edge can't be unpacked: sh no_room.sh noexec|full PHUX. On a disk that lets nothing run, and on
# one that is full, the server says so, opens terminals all the same, leaves nothing written by half, and has its edge
# once there is a place. PHUX is a release, with its edge inside. Linux alone: it mounts a small disk in memory, with sudo.
set -u
how=$1
here=$(mktemp -d)
disk=$here/state server=
mkdir -p "$here/home/.config/phux" "$here/bin" "$here/nothing" "$here/run" "$disk"
chmod 700 "$here/run"
printf '[defaults]\nshell = "/bin/sh"\n' >"$here/home/.config/phux/config.toml"
cp "$2" "$here/bin/phux"
: >"$here/log"

stop() {
    [ -z "$server" ] || { kill "$server" && wait "$server"; } 2>/dev/null
    server=
}
trap 'stop; sudo -n umount -l "$disk"; rm -rf "$here"' EXIT
sudo -n mount -t tmpfs -o "size=96m,mode=700,uid=$(id -u)" phux "$disk" || exit 1

no() {
    echo "NOT: $1"
    echo "--- the log"; tail -n 20 "$here/log"
    echo "--- the disk"; df -k "$disk"; find "$disk" -ls
    exit 1
}
# hold WHAT COMMAND...: it does.
hold() {
    what=$1
    shift
    "$@" || no "$what"
    echo "ok: $what"
}
# Within SECONDS. The server tries again every 30.
within() {
    left=$(($1 * 10))
    shift
    until "$@" >"$here/out" 2>&1; do
        left=$((left - 1))
        [ "$left" -gt 0 ] || return 1
        sleep 0.1
    done
}
# As on a computer that has nothing else of phux.
phux() {
    env -i PATH="$here/nothing" HOME="$here/home" SHELL=/bin/sh TERM=xterm-256color PHUX_PROFILE=no-room \
        XDG_STATE_HOME="$disk" XDG_RUNTIME_DIR="$here/run" TMPDIR="$here" "$here/bin/phux" "$@"
}
serve() {
    env -i PATH="$here/nothing" HOME="$here/home" SHELL=/bin/sh TERM=xterm-256color PHUX_PROFILE=no-room \
        XDG_STATE_HOME="$disk" XDG_RUNTIME_DIR="$here/run" TMPDIR="$here" "$here/bin/phux" server 2>>"$here/log" &
    server=$!
}
logged() { grep -q "$1" "$here/log"; }
says() { phux snapshot "$1" | grep -q "$2"; }
types() { phux send-keys "$1" "$2" Enter; }
opens() { phux new --json -s "$1" >"$here/out" && types "$1" 'echo from-$((40+2))' && within 10 says "$1" from-42; }
goes_on() { types "$1" 'echo still-$((40+3))' && within 10 says "$1" still-43; }
has_edge() { grep -lz "^$disk/.*/phux-edge" /proc/[0-9]*/cmdline 2>/dev/null | grep -q .; }
has_no_edge() { ! has_edge; }
nothing_by_half() { [ -z "$(find "$disk" -name '.new-*' -o -name phux-edge)" ]; }
refuses() { ! wait "$server"; }
# Takes all but KIB of the disk.
fill() {
    rm -f "$disk/filler"
    head -c "$(($(df -k --output=avail "$disk" | tail -n 1) - $1))K" /dev/zero >"$disk/filler"
}

if phux --version | grep "no edge"; then no "there is an edge inside"; fi
case $how in
noexec)
    sudo -n mount -o remount,noexec "$disk" || exit 1
    serve
    hold "the server answers" within 10 phux ls
    hold "it says that nothing may be run from there" within 10 logged "nothing may be run from that disk"
    hold "a terminal opens" opens one
    hold "the edge does not run" has_no_edge
    sudo -n mount -o remount,exec "$disk" || exit 1
    ;;
full)
    fill 0
    serve
    hold "without room for a store it says so, and ends" refuses
    hold "in words" logged "is full"
    server=
    hold "nothing is there by half" nothing_by_half
    fill 4096
    serve
    hold "with room for the store alone the server answers" within 10 phux ls
    hold "it says why there is no edge" within 10 logged "phux-edge can not be unpacked"
    hold "a terminal opens" opens one
    hold "nothing of the edge is there by half" nothing_by_half
    fill 0
    hold "a terminal goes on when the last of the disk is gone" goes_on one
    rm "$disk/filler"
    ;;
*) echo "noexec or full" >&2; exit 64 ;;
esac
hold "the edge runs once it has a place" within 40 has_edge
# One that is not of this build ends at once, again and again.
sleep 2
hold "and stays" has_edge
if logged "the edge is stopped"; then no "the edge is of this build"; fi
hold "the terminal went on meanwhile" says one from-42
hold "another one opens" opens two
echo "all went well"
