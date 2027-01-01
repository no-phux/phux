#!/bin/sh
# Fails when a Linux engine, or a program Blood built, needs more than the first x86-64 or 64-bit ARM processors have. The
# release's own check cannot see it: a program has code for newer ones too, chosen as it runs.
#
# usage: check-engine-baseline.sh PREFIX|FILE
set -eu
library=$1
[ ! -d "$1" ] || library=$1/lib/libghostty-vt.a
code=$(mktemp)
trap 'command rm -f "$code"' EXIT
# Without the C compiler's `__aarch64_cas4_acq` and the like, which ask the processor first.
objdump -d --no-show-raw-insn "$library" | sed '/<__aarch64_[a-z0-9_]*>:$/,/^$/d' >"$code"
# Not here: `tzcnt`, which older processors run as `bsf`, and what Blood's hashes and ciphers use
# after asking the processor.
case $(sed -n 's/.*file format //p' "$code" | head -n 1) in
elf64-x86-64) newer='%[yz]mm|[[:space:]](v[a-z0-9]+|(popcnt|lzcnt|bzhi|pdep|pext|andn|mulx|bls(r|i|msk)|(sh|sa|ro)[lr]x)[lqw]?)[[:space:]]' ;;
elf64-*aarch64) newer='[[:space:]]((cas|swp|ld(add|clr|eor|set))[a-z]*|[us]dot(\.[a-z0-9]+)?)[[:space:]]' ;;
*) exit 0 ;;
esac
found=$(grep -cE "$newer" "$code" || true)
[ "$found" = 0 ] && exit 0
echo "$library has $found instructions that older processors lack, such as:" >&2
grep -m5 -E "$newer" "$code" >&2
exit 1
