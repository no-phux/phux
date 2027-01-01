#!/usr/bin/env bash
# Makes what install-proof.sh installs and updates with, from the phux that people get: a copy of it and of
# its installer, with a key made here and another build's name written over their own. phux takes no key from
# outside, and nobody can sign with the real one for a test.
#
# usage: proof-phux.sh ARCHIVE OUT_DIR [EARLIER]     (phux-CHANNEL.COMMIT-TARGET.tar.gz each; needs minisign and perl)
#
# EARLIER is the archive of a build that people have. Its copy is OUT_DIR/earlier, to update from.
# With UNSIGNED=1 these phux also take an app without a certificate of Apple. All else is checked as ever.
set -euo pipefail
[ "$#" -eq 2 ] || [ "$#" -eq 3 ] || { sed -n '6p' "$0" >&2; exit 2; }
# shellcheck source=packaging/blood-desktop/served.sh
source "$(dirname "$0")/served.sh"
mkdir -p "$2"
out="$(cd "$2" && pwd)"
# The build that is installed first. No commit has this name.
first=facefacefacefacefacefacefacefacefaceface
# New keys of minisign 2 are of a kind that phux does not read yet. -E asks for one of the old kind.
minisign -G -E -W -f -p "$out/key.pub" -s "$out/key" >/dev/null 2>&1 ||
  minisign -G -W -f -p "$out/key.pub" -s "$out/key" >/dev/null
key="$(tail -n 1 "$out/key.pub")"
KEY=$key perl -pe "s/^RELEASE_KEYS='.*'\$/RELEASE_KEYS='\$ENV{KEY}'/" "$root/scripts/install.sh" >"$out/install.sh"
grep -qF "$key" "$out/install.sh"
# For an app without a certificate, which the installer refuses on a Mac.
grep -v -- '--check-notarization' "$out/install.sh" >"$out/install-unsigned.sh"
[ "$(diff "$out/install.sh" "$out/install-unsigned.sh" | grep -c '^<')" -eq 1 ]
copy() { # ARCHIVE PROGRAM
  [[ $(basename "$1") =~ ^phux-(next|blood)\.([0-9a-f]{40})-.*\.tar\.gz$ ]] || { echo "proof-phux.sh: not an archive of next or blood: $1" >&2; exit 2; }
  tar -xzOf "$1" "$(basename "$1" .tar.gz)/phux" >"$2"
  chmod 755 "$2"
  over "$2" "${BASH_REMATCH[2]}" "$first"
  takes_key "$2" "$key" "${UNSIGNED:-0}"
  "$2" --version
}
copy "$1" "$out/phux"
[ "$#" -eq 2 ] || copy "$3" "$out/earlier"
