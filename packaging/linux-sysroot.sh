#!/usr/bin/env bash
# Put the C headers and libraries of Ubuntu 22.04 into DIR, and print the compiler that builds against them.
#
# usage: BLOOD_CC="$(packaging/linux-sysroot.sh DIR)"
#
# A release of phux runs with glibc 2.35. Ubuntu 22.04 has no clang that reads what Blood emits, so its programs are
# built on a newer one, where a C file takes calls that the older glibc does not have (`__isoc23_strtoul`).
# check-binary-portability.sh says whether one did. apt checks the packages' signatures, and nothing is installed.
set -euo pipefail
# shellcheck source=dev/lib/output.sh
source "$(dirname "${BASH_SOURCE[0]}")/../dev/lib/output.sh"

[ "$#" -eq 1 ] || { phux_error "usage: linux-sysroot.sh DIR"; exit 2; }
mkdir -p "$1"
dir="$(cd "$1" && pwd)"
root="$dir/root" compiler="$dir/cc"
case "$(dpkg --print-architecture)" in
  amd64) from=http://archive.ubuntu.com/ubuntu ;;
  arm64) from=http://ports.ubuntu.com/ubuntu-ports ;;
  *) phux_error "no release of phux for this processor"; exit 2 ;;
esac
if [ ! -x "$compiler" ]; then
  mkdir -p "$root" "$dir"/apt/{lists,cache/archives,packages}
  keys=/usr/share/keyrings/ubuntu-archive-keyring.gpg
  for suite in jammy jammy-updates jammy-security; do
    echo "deb [signed-by=$keys] $from $suite main"
  done >"$dir/apt/sources.list"
  ubuntu() {
    apt-get -qq -o Dir::Etc::SourceList="$dir/apt/sources.list" -o Dir::Etc::SourceParts=/dev/null \
      -o Dir::State::Lists="$dir/apt/lists" -o Dir::Cache="$dir/apt/cache" -o Dir::State::status=/dev/null \
      -o Acquire::Retries=3 -o APT::Sandbox::User= "$@" >&2
  }
  ubuntu update
  (cd "$dir/apt/packages" && ubuntu download libc6 libc6-dev libcrypt1 libcrypt-dev libgcc-s1 libgcc-11-dev linux-libc-dev)
  for package in "$dir"/apt/packages/*.deb; do dpkg-deb -x "$package" "$root"; done
  # The packages count on /lib being /usr/lib, as on every installed system.
  for folder in lib lib64; do
    [ -d "$root/$folder" ] || continue
    mkdir -p "$root/usr/$folder"
    cp -a "$root/$folder/." "$root/usr/$folder/"
    rm -rf "${root:?}/$folder"
    ln -s "usr/$folder" "$root/$folder"
  done
  # A linker follows a link to /lib out of this folder, to the system's own.
  find "$root" -type l -lname '/*' | while IFS= read -r link; do
    ln -sfnr "$root$(readlink "$link")" "$link"
  done
  rm -rf "$dir/apt"
  printf '#!/bin/sh\nexec %s --sysroot=%q "$@"\n' "${BLOOD_CC:-clang}" "$root" >"$compiler.new"
  chmod +x "$compiler.new"
  mv "$compiler.new" "$compiler"
fi
echo "$compiler"
