#!/bin/sh
# Builds libghostty-vt.a from Blood and lays it out as an install prefix for GHOSTTY_DIR.
#
# usage: build.sh PREFIX [blood build options, such as --target ios-arm64]
# BLOOD is the compiler; GHOSTTY_INCLUDE holds libghostty's own headers, which the interface follows.
set -eu
prefix=$1
shift
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$prefix/lib"
cd "$here"
"${BLOOD:?set BLOOD to the compiler}" build gvt --emit staticlib --rt-prefix gvt -o "$prefix/lib/libghostty-vt.a" "$@" </dev/null
command rm -rf "$prefix/include"
cp -R "${GHOSTTY_INCLUDE:?set GHOSTTY_INCLUDE to the ghostty header directory}" "$prefix/include"
