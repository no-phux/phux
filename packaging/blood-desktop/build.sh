#!/usr/bin/env bash
# Build the desktop app's program with BLOOD, the compiler, for the oldest system it supports.
#
# usage: build.sh OUT
#
# Beside it go OUT-notices.md, for what is compiled in, OUT-voice, the program that turns speech into text
# (blood/voice), and OUT-voice-parts with what that one needs beside it. On Linux WGPU is the folder that
# .github/actions/wgpu-native filled, /usr/local if unset; the program looks for its library in `lib`
# beside itself.
set -euo pipefail
[ "$#" -eq 1 ] || { sed -n '4p' "$0" >&2; exit 2; }
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
mkdir -p "$(dirname "$1")"
out="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
: "${BLOOD:?names the compiler}"
# The speech engine of a Mac is built for macOS 15. On an older one the app runs without it, and says so.
(cd "$root" && MACOSX_DEPLOYMENT_TARGET=15.0 BLOOD_NO_RELR=1 bun tools/main.ts voice build voice.main --release -o "$out-voice")
rm -rf "$out-voice-parts"
mkdir "$out-voice-parts"
cp "$root/blood/.work/voice/hex-notices.md" "$out-voice-parts/HEX-NOTICES.md"
cp "$root/blood/.work/voice/host/vendor/transcribe/share/licenses/transcribe/LICENSE.silero_vad" "$out-voice-parts/"
if [ "$(uname -s)" = Darwin ]; then
  cp "$root"/blood/.work/voice/host/vendor/transcribe/metallib/{default,ggml-tensor}.metallib "$out-voice-parts/"
fi
case "$(uname -s)" in
  # The oldest that Blood can build for. It takes 15.0, and does not say so, when asked for an older one.
  Darwin) export MACOSX_DEPLOYMENT_TARGET=14.4 ;;
  Linux)
    # Without it notifications and file dialogs are left out, and nothing says so.
    pkg-config --exists dbus-1 || { echo "build.sh: install libdbus-1-dev" >&2; exit 1; }
    wgpu="${WGPU:-/usr/local}"
    [ -f "$wgpu/lib/libwgpu_native.so" ] || { echo "build.sh: no wgpu-native in $wgpu" >&2; exit 1; }
    cc="$(mktemp)"
    trap 'rm -f "$cc"' EXIT
    cat >"$cc" <<CC
#!/bin/sh
exec ${CC:-${BLOOD_CC:-clang}} -DUI_LINUX_HAS_WGPU=1 -I"$wgpu/include" -L"$wgpu/lib" '-Wl,-rpath,\$ORIGIN/lib' "\$@"
CC
    chmod +x "$cc"
    export BLOOD_CC="$cc"
    # Ubuntu 22.04 cannot load a program with packed relocations.
    export BLOOD_NO_RELR=1
    ;;
esac
cd "$root"
bun tools/main.ts desk build desk.main --release -o "$out"
# Blood's own list, from the commit that was built: it names more than the terminal engine's.
commit="$(jq -r .commit .config/blood-toolchain.json)"
theirs="${XDG_CACHE_HOME:-$HOME/.cache}/phux/blood/source-${commit:0:10}/THIRD-PARTY-NOTICES.md"
grep -q '^## wayland-protocols ' "$theirs"
# The Wayland protocols of the window kit and of ours, each with the licence at the top of its header.
protocols() {
  local header text
  for header in blood/.work/desk/{pkg/ui,desktop/native}/linux/third_party/*-client-protocol.h; do
    text="$(sed -n '/@section page_copyright_/,/<\/pre>/p' "$header" | sed '1,2d;$d;s/^ \* \{0,1\}//')"
    grep -q '^Copyright ' <<<"$text" || { echo "build.sh: no licence in $header" >&2; return 1; }
    printf '\n## %s (Wayland protocol)\n\n```text%s\n```\n' "$(basename "$header" -client-protocol.h)" "$text"
  done
}
# A Mac's program has none of them, and bindings.sh makes no headers there.
wayland=""
[ "$(uname -s)" != Linux ] || wayland="$(protocols)"
{ cat "$here/NOTICES.md" && echo "$wayland" && echo && sed 's/^#/##/' "$theirs"; } >"$out-notices.md"
