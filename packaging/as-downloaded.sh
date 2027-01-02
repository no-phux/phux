#!/usr/bin/env bash
# The Mac's archives in PACKED as a browser leaves them: marked as downloaded. Apple has to know each program in them as
# ours and as notarized, also what phux carries. Then the server that people have goes on with it (marked.ts). Nothing
# is taken off. An archive without Apple's signature fails.
#
# usage: as-downloaded.sh PACKED ID     (vX.Y.Z, or CHANNEL.COMMIT)
set -euo pipefail
[ $# -eq 2 ] || { sed -n '6p' "$0" >&2; exit 2; }
root="$(cd "$(dirname "$0")/.." && pwd)" packed="$(cd "$1" && pwd)" id=$2 mac=aarch64-apple-darwin
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mark() { xattr -r -w com.apple.quarantine "0081;$(printf %x "$(date +%s)");Safari;" "$@"; }
# The rule of `phux update`, with our team at Apple.
ours='-R=anchor apple generic and certificate leaf[subject.OU] = "AE44G4MFLU"'
known() { # PROGRAM
  codesign --verify --strict --verbose=2 "$ours" --check-notarization "$1" ||
    { echo "::error::Apple does not know $(basename "$1") of $id as ours and as notarized"; exit 1; }
}

mkdir "$work/new"
for name in phux phux-server; do
  cp "$packed/$name-$id-$mac.tar.gz" "$work/"
  mark "$work/$name-$id-$mac.tar.gz"
  tar -xzf "$work/$name-$id-$mac.tar.gz" -C "$work/new" --strip-components=1
done
phux="$work/new/phux" app="$work/new/phux Server.app"
# The one in Rust carries its terminal client, the one in Blood its edge.
for carried in "client:its Blood UI" "edge:its own edge"; do
  LC_ALL=C grep -aqF "phux carries ${carried#*:} here:" "$phux" || continue
  bun "$root/tools/main.ts" blood-carried take "${carried%%:*}" "$phux" "$work/new/carried-${carried%%:*}"
  chmod 755 "$work/new/carried-${carried%%:*}"
done
mark "$work/new"
judged=0
while IFS= read -r -d '' file; do
  [[ $(file -b "$file") == Mach-O* ]] || continue
  known "$file"
  judged=$((judged + 1))
done < <(find "$work/new" -type f -print0)
# phux, the one in the app, and at least one that phux carries.
[ "$judged" -ge 3 ] || { echo "::error::only $judged programs found in $id"; exit 1; }
spctl --assess --type execute --verbose=4 "$app"
echo "ok    Apple knows each of the $judged programs in $id"

[ -e .people-stable ] || bash "$root/packaging/published-phux.sh" stable "$PWD/.people-stable"
bun "$root/tools/main.ts" blood-upgrades marked "$PWD/.people-stable/bin/phux" "$phux"
