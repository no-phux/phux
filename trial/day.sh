#!/usr/bin/env bash
# A heavy day in the app on a Mac: pictures, and what the frames take. usage: day.sh APP PHUX_DIR OUT
set -uo pipefail
app=$1 cli=$2 out=$3
here="$(cd "$(dirname "$0")" && pwd)" root="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p "$out"; exec > >(tee "$out/said.txt") 2>&1
sed 's|^case "mark":|case "pull":\
  let f = window(), a = CGPoint(x: f.minX + Double(args[3])!, y: f.minY + Double(args[4])!), b = CGPoint(x: f.minX + Double(args[5])!, y: f.minY + Double(args[6])!)\
  post(.mouseMoved, a); post(.leftMouseDown, a)\
  for n in 1...30 { let p = CGFloat(n) / 30; post(.leftMouseDragged, CGPoint(x: a.x + (b.x - a.x) * p, y: a.y + (b.y - a.y) * p)) }\
  pause(2500); post(.leftMouseUp, b)\
case "where":\
  let f = window(), at = frame(of: args[3]); print(Int(at.midX - f.minX), Int(at.midY - f.minY), Int(at.width), Int(at.height))\
case "wheel":\
  let g = window(); post(.mouseMoved, CGPoint(x: g.minX + Double(args[3])!, y: g.minY + Double(args[4])!))\
  for _ in 1...Int(args[5])! { CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: Int32(args[6])!, wheel2: 0, wheel3: 0)!.post(tap: .cghidEventTap); pause(30) }\
&|' "$root/blood/desktop/patches/probe/mac.swift" > "$out/mac.swift"
xcrun swiftc -O -swift-version 5 -o "$out/mac" "$out/mac.swift" || exit 1
xcrun swiftc -O -swift-version 5 -o "$out/probe" "$root/packaging/blood-desktop/mac-probe.swift" || exit 1
"$out/probe" retina 900 > "$out/retina.txt" 2>&1 & display=$!
sleep 3; cat "$out/retina.txt"; sysctl -n machdep.cpu.brand_string hw.ncpu; defaults write com.apple.universalaccess reduceMotion -bool false; echo "reduced motion: $(defaults read com.apple.universalaccess reduceMotion 2>/dev/null || echo unset)"; system_profiler SPDisplaysDataType | sed -n 1,40p
h=/tmp/day; mkdir -p "$h/.config/phux" "$h/r"; chmod 700 "$h/r"
printf '[defaults]\nshell = "/bin/bash"\n' > "$h/.config/phux/config.toml"; printf "PS1='\\\\W \$ '\n" > "$h/.bash_profile"
envs=(HOME="$h" PHUX_SOCKET="$h/r/phux2.sock" SHELL=/bin/bash PHUX_NO_UPDATE_CHECK=1 PATH="$here/bin:$cli:/usr/bin:/bin:/usr/sbin:/sbin" BASH_SILENCE_DEPRECATION_WARNING=1 USER="$USER" LANG=en_US.UTF-8 TERM=xterm-256color)
p() { env -i "${envs[@]}" "$@"; }
p phux server > "$out/server.log" 2>&1 & server=$!
for _ in $(seq 100); do p phux ls > /dev/null 2>&1 && break; sleep 0.2; done
p bash "$here/seed.sh" || { tail -5 "$out/server.log"; exit 1; }
trap 'kill $server $display' EXIT
opened=(); for e in "${envs[@]}"; do case $e in PATH=* | PHUX_* | HOME=*) opened+=(--env "$e") ;; esac; done
open -n "${opened[@]}" --env BLOOD_UI_METAL_TRACE=2 --stdout "$out/app.log" --stderr "$out/app.log" "$app" --args --session api --size 1440x860
name="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Contents/Info.plist")"
for _ in $(seq 100); do pid="$(pgrep -nf "^$app/Contents/MacOS/$name")" && [ -n "$pid" ] && break; sleep 0.1; done
sleep 4
act() { "$out/mac" "$1" "$pid" "${@:2}"; }
n=0; shot() { n=$((n + 1)); screencapture -x "$out/$(printf %02d $n)-$1.png"; }
cpu() { ps -o time= -p "$pid" | awk -F'[:.]' '{ print ($1 * 60 + $2) * 1000 + $3 * 10 }'; }
# WHAT COMMAND...: what the frames took meanwhile, by the kit's own trace, and the CPU of the app.
timed() {
  local what=$1 from c0 t0 c1 t1; shift
  from=$(wc -l < "$out/app.log"); c0=$(cpu); t0=$(perl -MTime::HiRes=time -e 'printf "%d", time*1000')
  "$@"; sleep 0.7
  c1=$(cpu); t1=$(perl -MTime::HiRes=time -e 'printf "%d", time*1000')
  tail -n "+$((from + 1))" "$out/app.log" | grep 'offscreen=0' | awk -v what="$what" -v cpu=$((c1 - c0)) -v wall=$((t1 - t0)) '
    { for (i = 1; i <= NF; i++) { split($i, kv, "="); k = kv[1]; if (k == "n") n += kv[2]; if (k == "drops") d += kv[2]
        if (k ~ /^(present|permit|drawable|encode_commit|upload|glyph)_us$/) { split(kv[2], v, "/"); if (v[4] > max[k]) max[k] = v[4]; if (k == "present_us") all[++m] = v[4]; sum[k] += v[1] } } }
    END { for (i = 2; i <= m; i++) { x = all[i]; for (j = i - 1; j > 0 && all[j] > x; j--) all[j + 1] = all[j]; all[j + 1] = x }
      printf "%-22s %4d frames in %5d ms, %3d dropped, app cpu %5d ms = %.2f ms a frame; present half %.2f p95 %.2f worst %.2f; worst wait %.2f drawable %.2f, encode %.2f glyph %.2f\n", what, n, wall, d, cpu, n ? cpu / n : 0, all[int((m + 1) / 2)] / 1000, all[int(m * 0.95 + 0.5)] / 1000, all[m] / 1000, max["permit_us"] / 1000, max["drawable_us"] / 1000, max["encode_commit_us"] / 1000, max["glyph_us"] / 1000 }'
}
tabs() { for _ in 1 2 3 4 5 6; do act chord cmd-t; sleep 0.6; done; }
find_it() { act chord cmd-k; sleep 0.4; act type review; sleep 0.4; }
steps() { for _ in $(seq 20); do act chord down; done; }
typed() { act type "echo the quick brown fox jumps over the lazy dog"; }
timed settling sleep 3; shot open
timed "at rest, 5 s" sleep 5
timed "six new tabs" tabs; shot tabs
timed "typing" typed; shot typed
timed "Find, six letters" find_it; shot find
timed "Find, twenty steps" steps; shot find-steps
act chord escape; sleep 0.5
timed "scroll the list" act wheel 100 400 40 -1; shot list-end
timed "scroll it back" act wheel 100 400 40 1; shot list-top
timed "fold" act chord cmd-shift-l; shot folded
timed "unfold" act chord cmd-shift-l; shot unfolded
act chord cmd-shift-l; for i in 1 2 3 4; do screencapture -x "$out/fold-$i.png"; done; sleep 1
timed "unfold and fold, 3 times" eval 'for _ in 1 2 3 4 5; do act chord cmd-shift-l; sleep 0.4; done'
others() { act chord cmd-k; sleep 0.4; act type "all other sessions"; sleep 0.4; act chord return; }
timed "fold all others" others; shot others-folded
act tree > "$out/tree.txt"
read -r x y w2 h2 < <("$out/mac" where "$pid" web)
shot before-drag
if [ -n "${y:-}" ]; then read -r _ y3 _ _ < <("$out/mac" where "$pid" infra); echo "drag from $x $y to $y3"
  before=$(wc -l < "$out/app.log")
  act pull $((x + 20)) "$y" $((x + 20)) "$((y3 - 14))" & pulled=$!; sleep 3; shot dragging; wait "$pulled"; screencapture -x "$out/letgo-1.png"; screencapture -x "$out/letgo-2.png"; sleep 1; shot dropped
  tail -n "+$((before + 1))" "$out/app.log" | grep -c offscreen=0 | sed 's/^/frames of the drag, in pairs: /'; fi
timed "unfold all others" others; shot others-back
p phux ls > "$out/ls-after-drag.txt" 2>&1
open -n -a /usr/bin/true 2>/dev/null
act chord cmd-k; sleep 0.4; act type wall; sleep 0.4; act chord return; sleep 2; shot wall
wall="$(cat "$h/wall")"
timed "twenty panes at rest" sleep 3
p phux send-keys "@$wall" 'i=0; while :; do i=$((i+1)); echo "line $i of a flood that does not end, with some words to fill the row"; done' Enter
sleep 1; timed "a flood in one of 20" sleep 5; shot flood
timed "the flood again" sleep 5
sample "$pid" 3 -file "$out/flood.sample.txt" > /dev/null 2>&1
timed "typing by the flood" typed; shot flood-typed
p phux send-keys "@$wall" C-c
for i in 1 2 3; do timed "next tab $i" act chord cmd-shift-]; done
ps -o rss=,time= -p "$pid" | sed 's/^/memory in KiB, CPU time: /'
kill "$pid"
cp ~/Library/Logs/DiagnosticReports/"$name"* "$out/" 2>/dev/null && echo "FAIL crash reports"
exit 0
