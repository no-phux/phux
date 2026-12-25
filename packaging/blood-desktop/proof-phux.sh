#!/usr/bin/env bash
# Makes what install-proof.sh installs and updates with: phux and its installer as the blood channel has
# them, except that they trust a key made here. Nobody can sign with the real one for a test.
#
# usage: proof-phux.sh OUT_DIR     (GHOSTTY_DIR names the engine; needs minisign, cargo and jq)
#
# With UNSIGNED=1 this phux also takes an app without a certificate of Apple. All else is checked as ever.
set -euo pipefail
[ "$#" -eq 1 ] || { sed -n '5p' "$0" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$1"
out="$(cd "$1" && pwd)"
# The build that is installed first. No commit has this name.
first=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
source="$out/source"
mkdir "$source"
git -C "$root" archive HEAD | tar -xf - -C "$source"
# New keys of minisign 2 are of a kind that phux does not read yet. -E asks for one of the old kind.
minisign -G -E -W -f -p "$out/key.pub" -s "$out/key" >/dev/null 2>&1 ||
  minisign -G -W -f -p "$out/key.pub" -s "$out/key" >/dev/null
key="$(tail -n 1 "$out/key.pub")"
export key
perl -0pi -e 's/(RELEASE_KEYS: &\[&str\] = &\[).*?\];/$1"$ENV{key}"];/s or die' \
  "$source/crates/phux-client-runtime/src/release/signature.rs"
perl -pi -e "s/^RELEASE_KEYS='.*'\$/RELEASE_KEYS='\$ENV{key}'/" "$source/scripts/install.sh"
grep -qF "$key" "$source/scripts/install.sh"
cp "$source/scripts/install.sh" "$out/install.sh"
# For an app without a certificate, which the installer refuses on a Mac.
grep -v -- '--check-notarization' "$out/install.sh" >"$out/install-unsigned.sh"
[ "$(diff "$out/install.sh" "$out/install-unsigned.sh" | grep -c '^<')" -eq 1 ]
if [ "${UNSIGNED:-0}" = 1 ]; then
  perl -0pi -e 's/ and anchor apple generic[^#]*#/"#/ or die; s/\n *\.arg\("--check-notarization"\)// or die' \
    "$source/crates/phux/src/commands/update/desktop.rs"
fi
cd "$source"
# With its assertions phux takes itself for a developer's own, and leaves the app alone.
export CARGO_PROFILE_DEV_DEBUG_ASSERTIONS=false
PHUX_BUILD_CHANNEL=blood PHUX_BUILD_SHA="$first" PHUX_RELEASE_ARTIFACT=1 CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/target}" \
  CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked --bin phux --bin phux-mcp
built="${CARGO_TARGET_DIR:-$out/target}/debug"
LC_ALL=C grep -aqF "$first" "$built/phux"
cp "$built/phux" "$built/phux-mcp" "$out/"
[ -n "${CARGO_TARGET_DIR:-}" ] || rm -rf "${out:?}/target"
rm -rf "${source:?}"
