#!/bin/sh
# Builds the engine. BLOOD is the compiler (`bun tools/main.ts install-blood DIRECTORY`).
#
# usage: build.sh static PREFIX [blood build options, such as --target ios-arm64]
#          PREFIX/lib/libghostty-vt.a, for GHOSTTY_DIR=PREFIX. GHOSTTY_INCLUDE holds libghostty's headers.
#        build.sh dynamic FILE [options]
#        build.sh wasm FILE
#          BLOOD_WASM_LINKER is wasm-ld, or a command such as `zig wasm-ld`.
set -eu
kind=$1
out=$2
shift 2
here=$(cd "$(dirname "$0")" && pwd)
build() { "${BLOOD:?set BLOOD to the compiler}" build gvt --rt-prefix gvt "$@" </dev/null; }
case $out in /*) ;; *) out=$PWD/$out ;; esac
case $kind in
static)
    mkdir -p "$out/lib"
    command rm -rf "$out/include"
    cp -R "${GHOSTTY_INCLUDE:?set GHOSTTY_INCLUDE to the ghostty header directory}" "$out/include"
    cd "$here"
    build --emit staticlib -o "$out/lib/libghostty-vt.a" "$@"
    ;;
dynamic)
    cd "$here"
    build --emit cdylib -o "$out" "$@"
    ;;
wasm)
    # Blood cannot pick a type by target, so the 32-bit widths replace a file in a copy.
    work=$here/.blood/wasm32/gvt
    mkdir -p "$work"
    command rm -f "$work"/*.blood
    cp "$here"/*.blood "$here/package.lock" "$work/"
    cp "$here/word.wasm32" "$work/word.blood"
    # The host puts its callbacks in the function table, so the table is exported and can grow.
    printf '#!/bin/sh\nexec %s "$@" --export-table --growable-table\n' "${BLOOD_WASM_LINKER:-wasm-ld}" >"$work/../ld"
    chmod +x "$work/../ld"
    cd "$work"
    BLOOD_WASM_LD=$work/../ld build --target wasm32-unknown-unknown --emit cdylib -o "$out" "$@"
    ;;
*)
    echo "unknown kind: $kind" >&2
    exit 2
    ;;
esac
