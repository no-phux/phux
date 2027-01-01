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
root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$2"
out="$(cd "$2" && pwd)"
# The build that is installed first. No commit has this name.
first=facefacefacefacefacefacefacefacefaceface
# New keys of minisign 2 are of a kind that phux does not read yet. -E asks for one of the old kind.
minisign -G -E -W -f -p "$out/key.pub" -s "$out/key" >/dev/null 2>&1 ||
  minisign -G -W -f -p "$out/key.pub" -s "$out/key" >/dev/null
key="$(tail -n 1 "$out/key.pub")"
own="$(sed -nE "s/^RELEASE_KEYS='([^ ']+).*/\1/p" "$root/scripts/install.sh")"
over() { # PROGRAM OLD NEW: in it, where both must be as long
  [ -n "$2" ] && [ "${#2}" -eq "${#3}" ] || { echo "proof-phux.sh: '$3' is not as long as '$2'" >&2; exit 1; }
  OLD=$2 NEW=$3 LC_ALL=C perl -0777 -pi -e 's/\Q$ENV{OLD}\E/$ENV{NEW}/g or die "not in phux: $ENV{OLD}\n"' "$1"
}
KEY=$key perl -pe "s/^RELEASE_KEYS='.*'\$/RELEASE_KEYS='\$ENV{KEY}'/" "$root/scripts/install.sh" >"$out/install.sh"
grep -qF "$key" "$out/install.sh"
# For an app without a certificate, which the installer refuses on a Mac.
grep -v -- '--check-notarization' "$out/install.sh" >"$out/install-unsigned.sh"
[ "$(diff "$out/install.sh" "$out/install-unsigned.sh" | grep -c '^<')" -eq 1 ]
copy() { # ARCHIVE PROGRAM
  local certificate
  [[ $(basename "$1") =~ ^phux-(next|blood)\.([0-9a-f]{40})-.*\.tar\.gz$ ]] || { echo "proof-phux.sh: not an archive of next or blood: $1" >&2; exit 2; }
  tar -xzOf "$1" "$(basename "$1" .tar.gz)/phux" >"$2"
  chmod 755 "$2"
  over "$2" "$own" "$key"
  over "$2" "${BASH_REMATCH[2]}" "$first"
  if [ "$(uname -s)" = Darwin ]; then
    if [ "${UNSIGNED:-0}" = 1 ]; then
      certificate="$(sed -nE "s/.*'-R=identifier \"sh\.phux\.blood\"( and .*)' --check-notarization.*/\1/p" "$root/scripts/install.sh")"
      over "$2" "$certificate" "$(printf '%*s' "${#certificate}" '')"
      over "$2" --check-notarization --verbose=0000000001
    fi
    codesign --force --sign - "$2"
  fi
  "$2" --version
}
copy "$1" "$out/phux"
[ "$#" -eq 2 ] || copy "$3" "$out/earlier"
