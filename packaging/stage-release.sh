#!/usr/bin/env bash
# Make DIST, which holds what the builds of a numbered release made, into what people get: packages for
# apt and dnf, the design tokens, signatures. Then see that nothing is missing.
#
#   PHUX_MINISIGN_SECRET_KEY=... [PHUX_PACKAGES_GPG_KEY=...] stage-release.sh vX.Y.Z DIST [whole|no-image|no-desktop]
#
# A try without Apple's certificate has no disk image of the desktop app (no-image).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
[[ $# -ge 2 && $# -le 3 && $1 =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { sed -n '5p' "$0" >&2; exit 2; }
tag=$1 dist=$2 desktop=${3:-whole}
case "$desktop" in whole | no-image | no-desktop) ;; *) echo "stage-release.sh: $desktop?" >&2; exit 2 ;; esac

bash "$here/install-release-tools.sh" rpm minisign
bash "$here/pack-linux-packages.sh" "$tag" "$dist"
# For sites that pin a release instead of a commit.
cp "$here/../crates/phux-design/tokens/css/phux-tokens.css" "$dist/"
(cd "$dist" && shasum -a 256 phux-tokens.css >phux-tokens.css.sha256)
shopt -s nullglob
bash "$here/sign-release.sh" "$dist"/phux-*.tar.gz.sha256 "$dist"/phux-*.dmg.sha256 "$dist"/phux*.deb.sha256 \
  "$dist"/phux*.rpm.sha256 "$dist"/phux-tokens.css.sha256

linux=(x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu) mac=aarch64-apple-darwin number="${tag#v}"
signed=(phux-tokens.css "phux-server-$tag-$mac.tar.gz")
for target in "$mac" "${linux[@]}"; do
  signed+=("phux-$tag-$target.tar.gz")
  [ "$desktop" = no-desktop ] || signed+=("phux-desktop-$tag-$target.tar.gz")
done
[ "$desktop" != whole ] || signed+=("phux-desktop-$tag-$mac.dmg")
signed+=("phux_${number}_amd64.deb" "phux_${number}_arm64.deb" "phux-$number-1.x86_64.rpm" "phux-$number-1.aarch64.rpm")
missing=0
need() { [ -f "$dist/$1" ] || { echo "::error::the release has no $1" >&2; missing=1; }; }
for name in "${signed[@]}"; do
  for suffix in "" .sha256 .sha256.minisig; do need "$name$suffix"; done
done
need "phux-$tag.cdx.json"
exit "$missing"
