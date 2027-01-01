#!/usr/bin/env bash
# Installs phux and Phux Blood from the archives of a numbered release, with scripts/install.sh --app as a person
# does, before anybody else can. The network is a folder, and the archives are signed with a key made here.
#
# usage: stable-install.sh DIST [PHUX]     DIST holds phux-vX.Y.Z-TARGET and phux-desktop-vX.Y.Z-TARGET
#
# With PHUX, a program, DIST holds the app of a commit instead. Both are then packed here as a release would have
# them. Not on a Mac, where the app would lose Apple's signature. Needs jq, minisign and perl.
#
# UNSIGNED=true is for a try without Apple's certificate: the installer must refuse the app, and then does not ask for it.
set -euo pipefail
[ "$#" -eq 1 ] || [ "$#" -eq 2 ] || { sed -n '5p' "$0" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
dist="$(cd "$1" && pwd)"
fail() { echo "stable-install.sh: $*" >&2; exit 1; }
sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -c1-64; }
if [ "$(uname -s)" = Darwin ]; then
  target=aarch64-apple-darwin app="Phux Blood.app" build=Contents/Resources/phux-build program=Contents/MacOS/phux-blood
else
  target="$(uname -m)-unknown-linux-gnu" app=phux-blood build=phux-build program=phux-blood
fi
work="$(mktemp -d)" && work="$(cd "$work" && pwd -P)"
trap 'rm -rf "${work:?}"' EXIT
export SERVED="$work/served"
mkdir -p "$SERVED" "$work/tools" "$work/home" "$work/apps"

if [ "$#" -eq 2 ]; then
  [ "$target" != aarch64-apple-darwin ] || fail "a Mac's app cannot be packed again"
  version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)"
  mkdir "$work/app" "$work/cli"
  tar -xzf "$(find "$dist" -name "phux-desktop-*-$target.tar.gz")" -C "$work/app" --strip-components 1
  bash "$root/packaging/blood-desktop/bundle.sh" name "v$version" "$work/app/$app/$build"
  bash "$root/packaging/blood-desktop/bundle.sh" pack "$work/app/$app" "v$version" "$target" "$SERVED" >/dev/null
  cp "$2" "$work/cli/phux"
  bash "$root/packaging/pack-release.sh" --id "v$version" --target "$target" --bin-dir "$work/cli" --out-dir "$SERVED" >/dev/null
else
  find "$dist" -name "phux-*-$target.tar.gz*" -exec cp {} "$SERVED/" \;
  version="$(basename "$(find "$SERVED" -name "phux-desktop-v*-$target.tar.gz")" "-$target.tar.gz")"
  version="${version#phux-desktop-v}"
fi
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "no app of a release for $target in $dist"
cli="phux-v$version-$target.tar.gz"
[ -f "$SERVED/$cli" ] || fail "no $cli in $dist"

cat >"$work/tools/curl" <<'CURL'
#!/bin/sh
out=- url=
while [ "$#" -gt 0 ]; do
  case "$1" in -o) out="$2"; shift ;; https://*) url="$1" ;; esac
  shift
done
file="$SERVED/${url##*/}"
[ -f "$file" ] || { echo "curl: (22) The requested URL returned error: 404" >&2; exit 22; }
if [ "$out" = - ]; then cat "$file"; else cp "$file" "$out"; fi
CURL
chmod 755 "$work/tools/curl"
jq --arg version "$version" --arg target "$target" --arg digest "$(sum "$SERVED/$cli")" '
  .products.phux as $phux | .products.phux.version = $version | .products.phux.release = "v\($version)" |
  .products.phux.artifacts[$target].sha256 = $digest |
  .products["phux-blood"] = {version: $version, sha: $phux.sha}' \
  "$root/packaging/release-manifest/stable.json" >"$SERVED/stable.json"
minisign -G -W -f -p "$work/key.pub" -s "$work/key" >/dev/null
for file in "$SERVED"/*.sha256 "$SERVED/stable.json"; do
  minisign -S -s "$work/key" -m "$file" -x "$file.minisig" </dev/null >/dev/null
done
# This machine may have a phux, which the installer would leave in its place.
ROOT="$root"
# shellcheck source=install/lib/test-install-host-cli.sh
source "$root/install/lib/test-install-host-cli.sh"
installer_without_host_cli "$work/own.sh"
KEY="$(tail -n 1 "$work/key.pub")" perl -pe "s/^RELEASE_KEYS='.*'\$/RELEASE_KEYS='\$ENV{KEY}'/" "$work/own.sh" >"$work/install.sh"
grep -qF "$(tail -n 1 "$work/key.pub")" "$work/install.sh" || fail "the installer takes no key of ours"

# Nothing of a phux that is here already.
for name in $(env | sed -nE 's/^((PHUX|XDG)_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
export HOME="$work/home"
installs() { # INSTALLER
  PATH="$work/tools:$PATH" PHUX_NO_SERVICE=1 PHUX_REQUIRE_SIGNATURE=1 sh "$1" --app --no-repo --no-modify-path \
    --install-dir "$work/bin" --applications-dir "$work/apps"
}
# A try without Apple's certificate: the installer that people have must refuse the app, and a copy without that line goes on.
if [ "${UNSIGNED:-false}" = true ] && [ "$(uname -s)" = Darwin ]; then
  if installs "$work/install.sh" 2>"$work/refused"; then fail "an app that Apple has not notarized was installed"; fi
  grep -qF "Apple has not notarized this Phux Blood as ours; nothing was installed" "$work/refused" || fail "refused for another reason: $(cat "$work/refused")"
  [ ! -e "$work/apps/$app" ] && [ ! -e "$work/bin/phux" ] || fail "something was installed all the same"
  echo "ok    the app without Apple's notarization is refused"
  grep -v -- '--check-notarization' "$work/install.sh" >"$work/unsigned.sh"
  [ "$(diff "$work/install.sh" "$work/unsigned.sh" | grep -c '^<')" -eq 1 ] || fail "the installer asks for Apple's certificate in another way"
  mv "$work/unsigned.sh" "$work/install.sh"
fi
installs "$work/install.sh"

[ "$(cat "$work/apps/$app/$build")" = "v$version" ] || fail "the app is of another release"
[ "$(cat "$work/bin/.phux-blood-app")" = "$work/apps" ] || fail "phux update cannot find the app"
[ "$(uname -s)" != Darwin ] || [ "$(plutil -extract CFBundleShortVersionString raw "$work/apps/$app/Contents/Info.plist")" = "$version" ] ||
  fail "Info.plist has another version"
app_said="$("$work/apps/$app/$program" --version)"
said="$("$work/bin/phux" --version)"
echo "$app_said"
echo "$said"
[ "$#" -eq 2 ] || [ "$said" = "phux $version" ] || fail "phux is not $version"
[ "$#" -eq 2 ] || [ "$app_said" = "phux-blood $version" ] || fail "the app is not $version"
echo "ok    phux $version and its app are installed from a release's archives"
