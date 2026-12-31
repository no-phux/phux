#!/usr/bin/env bash
# Opens the Linux app on an X server and on a Wayland compositor without screens, types a command and
# takes a picture. Goes on after a failure; exits 1 if anything did not work.
#
# usage: linux-proof.sh PROGRAM OUT_DIR [ARGUMENT...]   (the arguments go to the app, such as the
# `--socket` of a server)
# Then it asks the accessibility bus, as a screen reader does, what the app is called and what is in it.
# Needs dbus-run-session, at-spi2-core, gdbus, xvfb xdotool imagemagick sway swaybg grim wtype and a Vulkan driver, such as Mesa's for the processor.
set -uo pipefail
[ "$#" -ge 2 ] || { sed -n '5p' "$0" >&2; exit 2; }
program=$1 out=$2
shift 2
mkdir -p "$out"
results="$out/results.txt"
: >"$results"
say() { echo "$*" | tee -a "$results"; }
within() { # SECONDS COMMAND...: until it succeeds
  local end=$((SECONDS + $1))
  shift
  until "$@"; do [ "$SECONDS" -lt "$end" ] || return 1; sleep 0.2; done
}
helpers=()
trap 'kill "${helpers[@]}" 2>/dev/null' EXIT
XDG_RUNTIME_DIR="$(mktemp -d)"
export XDG_RUNTIME_DIR
unset WAYLAND_DISPLAY DISPLAY

# NAME LOOK TYPE SHOWN ARGUMENT...: LOOK takes a picture into a file, TYPE types a line, and SHOWN says
# whether there is a window.
use() {
  local name=$1 look=$2 type=$3 shown=$4 app start typed="$XDG_RUNTIME_DIR/$1-typed"
  shift 4
  "$program" "$@" >"$out/$name.log" 2>&1 &
  app=$!
  start=$SECONDS
  # The first start on a cold machine took more than 6 s.
  within 40 "$shown" || say "FAIL  $name: no window"
  say "      $name: a window after $((SECONDS - start)) s"
  sleep 2
  if ! kill -0 "$app" 2>/dev/null; then say "FAIL  $name: it stopped: $(tail -3 "$out/$name.log" | tr '\n' ' ')"; return; fi
  "$look" "$out/$name-open.png" || say "FAIL  $name: no picture"
  "$type" "echo TYPED_in_\$((40+2)) | tee $typed"
  if within 10 grep -qsx TYPED_in_42 "$typed"; then say "ok    $name: the shell got what was typed"; else say "FAIL  $name: the shell got nothing"; fi
  sleep 1
  "$look" "$out/$name-typed.png"
  if kill -0 "$app" 2>/dev/null; then say "ok    $name: still running"; else say "FAIL  $name: it stopped"; fi
  kill "$app" 2>/dev/null
  if ! within 20 gone "$app"; then say "FAIL  $name: it did not end when it was told to"; kill -9 "$app" 2>/dev/null; fi
  wait "$app" 2>/dev/null
}
gone() { ! kill -0 "$1" 2>/dev/null; }

# What waits for a display server that does not answer waits a while, not for ever.
x_look() { timeout 30 import -window root "$1"; }
x_type() { timeout 30 xdotool type --delay 20 "$1" && timeout 30 xdotool key Return; }
# The window kit names the class after the program's file. The menu entry finds the window by it.
x_shown() { timeout 5 xdotool search --onlyvisible --class '^Phux-blood$' >/dev/null 2>&1; }
# Without -noreset it starts over when the last window goes, and refuses the app that comes just then.
Xvfb :77 -noreset -screen 0 1280x800x24 >"$out/xvfb.log" 2>&1 &
helpers+=($!)
sleep 2
DISPLAY=:77 use x11 x_look x_type x_shown "$@"

# PROGRAM ARGUMENT...: prints the names of the apps on the accessibility bus until Phux Blood is there.
# shellcheck disable=SC2016
reader='
ask() { gdbus call "$@" 2>/dev/null; }
bus="$(ask --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress | cut -d"'"'"'" -f2)"
ask --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled "<true>" >/dev/null
ask --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status ScreenReaderEnabled "<true>" >/dev/null
"$@" >"$APP_LOG" 2>&1 &
app=$!
for n in $(seq 100); do
  for name in $(ask --address "$bus" --dest org.a11y.atspi.Registry --object-path /org/a11y/atspi/accessible/root --method org.a11y.atspi.Accessible.GetChildren | grep -o ":[0-9.]*"); do
    said="$(ask --address "$bus" --dest "$name" --object-path /org/a11y/atspi/accessible/root --method org.freedesktop.DBus.Properties.Get org.a11y.atspi.Accessible Name)"
    echo "$name $said"
    case "$said" in *"Phux Blood"*) kill "$app"; exit 0 ;; esac
  done
  sleep 0.1
done
kill "$app" || { wait "$app"; echo "it ended by itself with $?: $(tail -n 2 "$APP_LOG")"; }
exit 1'
if DISPLAY=:77 APP_LOG="$out/reader-app.log" timeout 60 dbus-run-session -- sh -c "$reader" sh "$program" "$@" >"$out/reader.txt" 2>&1; then
  say "ok    reader: it is called Phux Blood"
else
  say "FAIL  reader: not called Phux Blood: $(tail -2 "$out/reader.txt" | tr '\n' ' ')"
fi

w_look() { timeout 30 grim "$1"; }
# In one call: the keyboard comes and goes with wtype, and there is no other.
w_type() { timeout 30 wtype -s 500 -d 20 "$1" -k Return -s 500; }
w_shown() { timeout 5 swaymsg -s "$(cat "$XDG_RUNTIME_DIR/sway-socket")" -t get_tree | grep -q sh.phux.blood; }
# NAME: how light an empty place of the panes is.
light() { convert "$out/$1-typed.png" -crop 40x40+900+500 +repage -format '%[fx:int(mean*10000)]' info:; }
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
# shellcheck disable=SC2016
echo 'exec sh -c "echo $SWAYSOCK >$XDG_RUNTIME_DIR/sway-socket; echo $WAYLAND_DISPLAY >$XDG_RUNTIME_DIR/display"' >"$XDG_RUNTIME_DIR/sway"
echo 'output * bg #ffffff solid_color' >>"$XDG_RUNTIME_DIR/sway"
sway -c "$XDG_RUNTIME_DIR/sway" >"$out/sway.log" 2>&1 &
helpers+=($!)
if within 10 test -s "$XDG_RUNTIME_DIR/display"; then
  WAYLAND_DISPLAY="$(cat "$XDG_RUNTIME_DIR/display")"
  export WAYLAND_DISPLAY
  use wayland w_look w_type w_shown "$@"
  # The screen is white behind the dark window. Without alpha the window gets darker.
  mkdir -p "$XDG_RUNTIME_DIR/config/phux"
  printf '[rune]\nglass = 60\n' >"$XDG_RUNTIME_DIR/config/phux/config.toml"
  XDG_CONFIG_HOME="$XDG_RUNTIME_DIR/config" use see-through w_look w_type w_shown "$@"
  if [ "$(light see-through)" -gt "$(light wayland)" ]; then say "ok    see-through: the desktop shows"; else say "FAIL  see-through: nothing shows"; fi
else
  say "FAIL  wayland: no compositor: $(tail -1 "$out/sway.log")"
fi
! grep -q '^FAIL' "$results"
