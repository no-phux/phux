#!/usr/bin/env bash
# Which keys a program in a pane gets on Linux: each is pressed in the real app on an X server without a screen, and
# what arrives is compared with what a terminal sends. usage: keys.sh DESK PHUX OUT_DIR
# Needs Xvfb and xdotool. A headless script cannot show this, since a window's own keys are taken before the app.
set -uo pipefail
desk=$1 phux=$2 out=$3 failed=0
mkdir -p "$out"
home="$(mktemp -d /tmp/keys.XXXX)"
chmod 700 "$home"
exec 9>"$home/display"
Xvfb -displayfd 9 -screen 0 1280x800x24 -nolisten tcp >"$out/xvfb.log" 2>&1 &
screen=$! server='' app=''
trap 'kill $app $server $screen 2>/dev/null; wait 2>/dev/null; rm -rf "$home"' EXIT
for _ in $(seq 50); do [ -s "$home/display" ] && break; sleep 0.1; done
unset WAYLAND_DISPLAY XDG_CONFIG_HOME XDG_STATE_HOME DBUS_SESSION_BUS_ADDRESS AT_SPI_BUS_ADDRESS
for name in $(compgen -e PHUX_); do unset "$name"; done
DISPLAY=":$(cat "$home/display")"
export DISPLAY HOME="$home" XDG_RUNTIME_DIR="$home" PHUX_SOCKET="$home/s" PHUX_BIN="$phux" SHELL=/bin/sh LANG=C.UTF-8
got="$home/got"
: >"$got"
"$phux" server --socket "$PHUX_SOCKET" >"$out/server.log" 2>&1 &
server=$!
for _ in $(seq 50); do [ -S "$PHUX_SOCKET" ] && break; sleep 0.1; done
"$phux" new -s keys --json -- /bin/sh -c "stty raw -echo; exec cat >'$got'" >/dev/null
"$desk" --session keys >"$out/app.log" 2>&1 &
app=$!
window=''
for _ in $(seq 100); do window="$(xdotool search --onlyvisible --name . 2>/dev/null | tail -1)"; [ -n "$window" ] && break; sleep 0.1; done
[ -n "$window" ] || { echo "FAIL  the app opened no window"; cat "$out/app.log"; exit 1; }
xdotool windowfocus --sync "$window"
size() { stat -c %s "$got"; }
# The first key arrives once the pane is there.
for _ in $(seq 50); do xdotool key a; sleep 0.1; [ "$(size)" -gt 0 ] && break; done
sleep 0.5
# KEY WANT: what xdotool presses, and the bytes a program gets, as hex.
gives() {
  local before now='' _
  before="$(size)"
  xdotool key --delay 20 "$1"
  for _ in $(seq 40); do now="$(tail -c "+$((before + 1))" "$got" | od -An -tx1 | tr -d ' \n')"; [ "$now" = "$2" ] && break; sleep 0.02; done
  if ! kill -0 "$app" 2>/dev/null; then echo "FAIL  $1 ended the app"; exit 1; fi
  if [ "$now" = "$2" ]; then echo "ok    $1"; else echo "FAIL  $1: got '$now', not '$2'"; failed=1; fi
}
hex() { printf '%b' "$1" | od -An -tx1 | tr -d ' \n'; }
n=1
for letter in a b c d e f g h i j k l m n o p q r s t u v w x y z; do
  gives "ctrl+$letter" "$(printf %02x "$n")"
  gives "alt+$letter" "1b$(hex "$letter")"
  n=$((n + 1))
done
while read -r key want; do [ -n "$key" ] && gives "$key" "$(hex "$want")"; done <<'KEYS'
ctrl+space \x00
ctrl+bracketleft \x1b
ctrl+backslash \x1c
ctrl+bracketright \x1d
Tab \t
shift+Tab \x1b[Z
Return \r
Escape \x1b
BackSpace \x7f
alt+BackSpace \x1b\x7f
alt+Return \x1b\r
alt+period \x1b.
Up \x1b[A
Down \x1b[B
Right \x1b[C
Left \x1b[D
ctrl+Left \x1b[1;5D
ctrl+Right \x1b[1;5C
alt+Left \x1b[1;3D
shift+Up \x1b[1;2A
Home \x1b[H
End \x1b[F
Insert \x1b[2~
Delete \x1b[3~
Prior \x1b[5~
Next \x1b[6~
67 \x1bOP
68 \x1bOQ
69 \x1bOR
70 \x1bOS
71 \x1b[15~
72 \x1b[17~
73 \x1b[18~
74 \x1b[19~
75 \x1b[20~
76 \x1b[21~
96 \x1b[24~
87 \x1b[F
90 \x1b[2~
88 \x1b[B
80 \x1b[A
91 \x1b[3~
83 \x1b[D
85 \x1b[C
alt+shift+b \x1bB
ctrl+slash \x1f
ctrl+2 \x00
ctrl+6 \x1e
ctrl+Tab \x1b[27;5;9~
ctrl+shift+Tab \x1b[27;6;9~
ctrl+Return \x1b[27;5;13~
shift+Insert \x1b[2;2~
KEYS
exit "$failed"
