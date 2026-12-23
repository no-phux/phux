#!/bin/sh
# Fetches the libghostty headers whose interface this engine implements, and prints their directory.
#
# usage: headers.sh DIRECTORY
#
# `bun tools/main.ts ghostty-pin` keeps the revision equal to the one phux's bindings are for.
set -eu
revision=c477621ed16b86de5ea497f98c6f8b1c5704216d
archive_sha256=ac4ecab6a38d2e9dc28aacd3e4e643a24c4971ee4f437c223311b21b93f6d140
to=$1
mkdir -p "$to"
curl -fsSL --retry 3 "https://codeload.github.com/phall1/ghostty/tar.gz/$revision" -o "$to/ghostty.tar.gz"
got=$(if command -v sha256sum >/dev/null; then sha256sum "$to/ghostty.tar.gz"; else shasum -a 256 "$to/ghostty.tar.gz"; fi)
[ "${got%% *}" = "$archive_sha256" ] || { echo "libghostty source checksum mismatch" >&2; exit 1; }
tar -xzf "$to/ghostty.tar.gz" -C "$to" "ghostty-$revision/include"
echo "$to/ghostty-$revision/include"
