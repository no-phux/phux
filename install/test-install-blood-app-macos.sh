#!/usr/bin/env bash
# scripts/install.sh --app --channel blood on macOS: Phux Blood.app goes beside Phux.app, whose files do
# not change, and a bundle that is not sealed, not Phux Blood or not notarized is refused. The bundles are sealed ad hoc
# and the network is a fake curl. Elsewhere it says it was skipped.
set -euo pipefail
export PHUX_NO_SERVICE=1 PHUX_NO_REPO=1
if [[ $(uname -s) != Darwin ]]; then
  echo "Phux Blood macOS checks skipped: not macOS"
  exit 0
fi
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# shellcheck source=install/lib/test-install-system-path.sh
source "$ROOT/install/lib/test-install-system-path.sh"
system_path_without_minisign "$TMP/system"
SH="$(command -v dash || echo /bin/sh)"
TARGET=aarch64-apple-darwin
export HOME="$TMP/home" SERVED="$TMP/served"
unset PHUX_CHANNEL PHUX_INSTALL_DIR PHUX_DESKTOP_APPLICATIONS_DIR PHUX_REQUIRE_SIGNATURE
APPS="$TMP/Applications"
mkdir -p "$HOME" "$TMP/bin" "$SERVED" "$TMP/pack" "$TMP/build" "$APPS/Phux.app"
echo rust > "$APPS/Phux.app/file"
cat > "$TMP/bin/curl" <<'CURL'
#!/bin/sh
out="" url=""
while [ "$#" -gt 0 ]; do
  case "$1" in -o | -O) out="$2"; shift ;; https://*) url="$1" ;; esac
  shift
done
[ -f "$SERVED/${url##*/}" ] || exit 22
cp "$SERVED/${url##*/}" "$out"
CURL
chmod 755 "$TMP/bin/curl"
# shellcheck source=install/lib/test-install-host-cli.sh
source "$ROOT/install/lib/test-install-host-cli.sh"
installer_without_host_cli "$TMP/host-free.sh"
# Launch Services must not learn of a test bundle.
sed "s|^  lsregister=/.*|  lsregister=/usr/bin/true|" "$TMP/host-free.sh" > "$TMP/install.sh"

fail() { echo "FAIL: $*" >&2; exit 1; }
installer() {
  PATH="$TMP/bin:$SYSTEM_PATH:/usr/sbin" "$SH" "$TMP/install.sh" --os darwin --arch arm64 --install-dir "$TMP/cli" \
    --no-modify-path --applications-dir "$APPS" --app --channel blood
}
refused() {
  if installer >"$TMP/out" 2>"$TMP/err"; then fail "accepted: $1"; fi
  grep -Fq -- "$1" "$TMP/err" || fail "expected '$1', got: $(cat "$TMP/err")"
}
sha() { shasum -a 256 "$1" | cut -d' ' -f1; }

commit="$(jq -r .products.phux.sha "$ROOT/packaging/release-manifest/blood.json")"
app_commit="$(jq -r '.products["phux-blood"].sha' "$ROOT/packaging/release-manifest/blood.json")"
printf '#!/bin/sh\n# blood\n' > "$TMP/build/phux"
chmod 755 "$TMP/build/"*
bash "$ROOT/packaging/pack-release.sh" --id "blood.$commit" --target "$TARGET" --bin-dir "$TMP/build" \
  --out-dir "$SERVED" >/dev/null 2>&1
jq --indent 2 --arg digest "$(sha "$SERVED/phux-blood.$commit-$TARGET.tar.gz")" \
  ".products.phux.artifacts[\"$TARGET\"].sha256 = \$digest" \
  "$ROOT/packaging/release-manifest/blood.json" > "$SERVED/blood.json"

app="$TMP/pack/Phux Blood.app"
# MARKER [IDENTIFIER]: a sealed bundle.
seal() {
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp /usr/bin/true "$app/Contents/MacOS/phux-blood"
  sed "s/@VERSION@/1.2.3/; s/@BUILD@/1.2.3/; s/sh.phux.blood/${2:-sh.phux.blood}/" \
    "$ROOT/packaging/blood-desktop/Info.plist" > "$app/Contents/Info.plist"
  echo "blood.$app_commit" > "$app/Contents/Resources/phux-build"
  echo "$1" > "$app/Contents/Resources/marker"
  codesign --force --sign - "$app" 2>/dev/null || fail "could not seal $app"
}
serve() { bash "$ROOT/packaging/blood-desktop/bundle.sh" pack "$app" "blood.$app_commit" "$TARGET" "$SERVED" >/dev/null; }

seal first
serve
# As it is, the installer wants Apple's word. The rest is tried without that line.
refused 'Apple has not notarized this Phux Blood as ours; nothing was installed'
[[ ! -e "$APPS/Phux Blood.app" ]] || fail "a refused app was installed"
grep -v -- '--check-notarization' "$TMP/install.sh" > "$TMP/unsigned.sh"
mv "$TMP/unsigned.sh" "$TMP/install.sh"
installer >"$TMP/out" 2>"$TMP/err" || fail "install: $(cat "$TMP/err")"
[[ $(cat "$APPS/Phux Blood.app/Contents/Resources/marker") == first ]] || fail "not installed"
codesign --verify --deep --strict "$APPS/Phux Blood.app" || fail "the seal broke on the way"
[[ $(cat "$APPS/Phux.app/file") == rust ]] || fail "Phux.app changed"
grep -q blood "$TMP/cli/phux" || fail "no CLI of the channel"
grep -Fxq "Phux Blood is installed. Open Phux Blood from $(cd "$APPS" && pwd -P)." "$TMP/out" \
  || fail "last line: $(cat "$TMP/out")"

seal second
serve
installer >/dev/null 2>"$TMP/err" || fail "reinstall: $(cat "$TMP/err")"
[[ $(cat "$APPS/Phux Blood.app/Contents/Resources/marker") == second ]] || fail "not replaced"

seal broken
echo changed > "$app/Contents/Resources/marker"
serve
refused 'signature does not verify'
seal other sh.phux.other
serve
refused 'is not Phux Blood'
[[ $(cat "$APPS/Phux Blood.app/Contents/Resources/marker") == second ]] || fail "a refused archive changed the app"
echo "Phux Blood macOS install test passed"
