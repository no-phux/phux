# shellcheck shell=bash
# For a proof that installs or updates from a folder in place of the network. Sourced; needs minisign, jq and perl.
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
fail() { echo "$(basename "$0"): $*" >&2; exit 1; }
sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -c1-64; }
# shellcheck disable=SC2034 # for who sources this
if [ "$(uname -s)" = Darwin ]; then
  target=aarch64-apple-darwin app="Phux Blood.app" build=Contents/Resources/phux-build program=Contents/MacOS/phux-blood
else
  target="$(uname -m)-unknown-linux-gnu" app=phux-blood build=phux-build program=phux-blood
fi

# PROGRAM OLD NEW: written over it in the program, where both must be as long.
over() {
  [ -n "$2" ] && [ "${#2}" -eq "${#3}" ] || fail "'$3' is not as long as '$2'"
  OLD=$2 NEW=$3 LC_ALL=C perl -0777 -pi -e 's/\Q$ENV{OLD}\E/$ENV{NEW}/g or die "not in phux: $ENV{OLD}\n"' "$1"
}

# PROGRAM KEY [UNSIGNED]: this phux takes what KEY signed, and with UNSIGNED=1 also an app without a certificate of Apple.
takes_key() {
  local own certificate
  own="$(sed -nE "s/^RELEASE_KEYS='([^ ']+).*/\1/p" "$root/scripts/install.sh")"
  over "$1" "$own" "$2"
  [ "$(uname -s)" = Darwin ] || return 0
  if [ "${3:-0}" = 1 ]; then
    certificate="$(sed -nE "s/.*'-R=identifier \"sh\.phux\.blood\"( and .*)' --check-notarization.*/\1/p" "$root/scripts/install.sh")"
    over "$1" "$certificate" "$(printf '%*s' "${#certificate}" '')"
    over "$1" --check-notarization --verbose=0000000001
  fi
  codesign --force --options runtime --sign - "$1"
}

# FILE: a curl that answers from the folder $SERVED.
serving_curl() {
  cat >"$1" <<'CURL'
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
  chmod 755 "$1"
}

# VERSION KEY: stable has it, with what is in $SERVED, signed.
serve_stable() {
  local cli="phux-v$1-$target.tar.gz" file
  jq --arg version "$1" --arg target "$target" --arg file "$cli" --arg digest "$(sum "$SERVED/$cli")" '
    .products.phux as $phux | .products.phux.version = $version | .products.phux.release = "v\($version)" |
    .products.phux.artifacts[$target] = {name: $file, sha256: $digest,
      url: "https://github.com/no-phux/phux/releases/download/v\($version)/\($file)"} |
    .products["phux-blood"] = {version: $version, sha: $phux.sha}' \
    "$root/packaging/release-manifest/stable.json" >"$SERVED/stable.json"
  for file in "$SERVED"/*.sha256 "$SERVED/stable.json"; do
    minisign -S -s "$2" -m "$file" -x "$file.minisig" </dev/null >/dev/null
  done
}

# KEY_PUB FILE: the installer, which takes that key. This machine may have a phux, which it would leave in its place.
installer_with_key() {
  ROOT="$root"
  # shellcheck source=install/lib/test-install-host-cli.sh
  source "$root/install/lib/test-install-host-cli.sh"
  installer_without_host_cli "$2.own"
  KEY="$(tail -n 1 "$1")" perl -pe "s/^RELEASE_KEYS='.*'\$/RELEASE_KEYS='\$ENV{KEY}'/" "$2.own" >"$2"
  grep -qF "$(tail -n 1 "$1")" "$2" || fail "the installer takes no key of ours"
}

# INSTALLER: this copy, for a try, asks for no certificate of Apple any more.
without_certificate() {
  grep -v -- '--check-notarization' "$1" >"$1.unsigned"
  [ "$(diff "$1" "$1.unsigned" | grep -c '^<')" -eq 1 ] || fail "the installer asks for Apple's certificate in another way"
  mv "$1.unsigned" "$1"
}

# DIR: the version of the release that is in it.
version_in() {
  local version
  version="$(basename "$(find "$1" -name "phux-v*-$target.tar.gz")" "-$target.tar.gz")"
  version="${version#phux-v}"
  [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "no phux of a release for $target in $1"
  [[ $version == [01].* ]] || [ -f "$1/phux-desktop-v$version-$target.tar.gz" ] || fail "no app of $version in $1"
  echo "$version"
}
