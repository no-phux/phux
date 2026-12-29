#!/usr/bin/env bash
# scripts/install.sh --app on macOS: the app lands under the name its archive
# carries (Phux.app, or "Phux Rune.app" from a release before the rename, which
# updates itself only from that path), an earlier "Phux Rune.app" beside a new
# Phux.app is retired only when it is this app, and what must be refused is
# refused. The bundles are real
# and sealed ad hoc, so codesign, PlistBuddy and ditto are the host's; the
# network is a fake curl. Elsewhere it says it was skipped.
set -euo pipefail
export PHUX_NO_SERVICE=1 PHUX_NO_REPO=1
if [[ $(uname -s) != Darwin ]]; then
  echo "install --app macOS checks skipped: not macOS"
  exit 0
fi
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# shellcheck source=install/lib/test-install-system-path.sh
source "$ROOT/install/lib/test-install-system-path.sh"
system_path_without_minisign "$TMP/system"
SH="$(command -v dash || echo /bin/sh)"
VERSION=0.1.0-alpha.9
ARCHIVE="phux-rune-$VERSION-macos-arm64.zip"
export HOME="$TMP/home" SERVED="$TMP/served"
unset PHUX_CHANNEL PHUX_INSTALL_DIR PHUX_DESKTOP_APPLICATIONS_DIR PHUX_REQUIRE_SIGNATURE
APPS="$TMP/Applications"
mkdir -p "$HOME/.local/bin" "$TMP/bin" "$SERVED" "$TMP/pack"

cat > "$TMP/bin/curl" <<'EOF'
#!/bin/sh
out="" url=""
while [ "$#" -gt 0 ]; do
  case "$1" in -o | -O) out="$2"; shift ;; https://*) url="$1" ;; esac
  shift
done
[ -f "$SERVED/${url##*/}" ] || exit 22
cp "$SERVED/${url##*/}" "$out"
EOF
# Launch Services must never learn a test bundle as the phux:// handler, so
# the installer under test registers with this recorder instead.
printf '#!/bin/sh\necho "$*" >> "$SERVED/registered"\n' > "$TMP/bin/lsregister"
chmod 755 "$TMP/bin/curl" "$TMP/bin/lsregister"
sed "s|^  lsregister=/.*|  lsregister=$TMP/bin/lsregister|" "$ROOT/scripts/install.sh" > "$TMP/install.sh"
grep -Fxq "  lsregister=$TMP/bin/lsregister" "$TMP/install.sh" || { echo "FAIL: lsregister not replaced" >&2; exit 1; }
# The app finds this CLI, so the installer leaves it alone.
printf '#!/bin/sh\n' > "$HOME/.local/bin/phux"
chmod 755 "$HOME/.local/bin/phux"

fail() { echo "FAIL: $*" >&2; exit 1; }
installer() {
  PATH="$TMP/bin:$SYSTEM_PATH" "$SH" "$TMP/install.sh" --os darwin --arch arm64 --app \
    --applications-dir "$APPS" "$@"
}
refused() {
  local message="$1"
  if installer >"$TMP/out" 2>"$TMP/err"; then fail "accepted: $message"; fi
  grep -Fq -- "$message" "$TMP/err" || fail "expected '$message', got: $(cat "$TMP/err")"
}
identifier() { /usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$1/Contents/Info.plist"; }
marker() { cat "$1/Contents/Resources/marker"; }
apps() { (cd "$APPS" && ls); }

# DIR NAME IDENTIFIER MARKER: a sealed bundle named NAME.
make_app() {
  local app="$1/$2"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp /usr/bin/true "$app/Contents/MacOS/phux-rune"
  printf '%s\n' "$4" > "$app/Contents/Resources/marker"
  cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>$3</string>
  <key>CFBundleExecutable</key><string>phux-rune</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
</dict></plist>
EOF
  codesign --force --sign - "$app" 2>/dev/null || fail "could not seal $app"
}
# NAME...: the release archive holding those bundles from the pack directory.
serve() {
  rm -f "$SERVED/$ARCHIVE"
  (cd "$TMP/pack" && zip -qr "$SERVED/$ARCHIVE" "$@")
  cat > "$SERVED/rune.json" <<EOF
{
  "schema": 1,
  "version": "$VERSION",
  "sha": "$(printf 'a%.0s' {1..40})",
  "protocol": "3.4",
  "targets": {
    "aarch64-apple-darwin": {
      "sha256": "$(shasum -a 256 "$SERVED/$ARCHIVE" | cut -d' ' -f1)",
      "size": 7
    }
  }
}
EOF
}
release() {
  rm -rf "$TMP/pack"
  mkdir "$TMP/pack"
  make_app "$TMP/pack" "$1" sh.phux.rune "$2"
  serve "$1"
}

# --- a fresh install ----------------------------------------------------------
release Phux.app first
installer >"$TMP/out" 2>"$TMP/err" || fail "install: $(cat "$TMP/err")"
[[ $(apps) == Phux.app ]] || fail "fresh install left: $(apps)"
[[ $(marker "$APPS/Phux.app") == first ]] || fail "bundle not installed"
[[ ! -s $TMP/err ]] || fail "a default install said more: $(cat "$TMP/err")"
grep -Fxq "Phux is installed. Open Phux from $(cd "$APPS" && pwd -P)." "$TMP/out" \
  || fail "last line: $(cat "$TMP/out")"
grep -Fxq -- "-f $APPS/Phux.app" "$SERVED/registered" || fail "not registered: $(cat "$SERVED/registered")"

# --- the earlier name ---------------------------------------------------------
# Only the earlier install is there: it is replaced, and one app remains.
rm -rf "$APPS/Phux.app"
make_app "$APPS" "Phux Rune.app" sh.phux.rune earlier
release Phux.app second
installer --verbose >"$TMP/out" 2>"$TMP/err" || fail "replace: $(cat "$TMP/err")"
[[ $(apps) == Phux.app ]] || fail "the earlier app was not replaced: $(apps)"
[[ $(marker "$APPS/Phux.app") == second ]] || fail "not the new bundle"
grep -Fq "removed $APPS/Phux Rune.app" "$TMP/err" || fail "--verbose must name what was removed"

# Both are there, as after a drag from the disk image: still one app.
make_app "$APPS" "Phux Rune.app" sh.phux.rune earlier
release Phux.app third
installer >/dev/null 2>"$TMP/err" || fail "update beside the earlier app: $(cat "$TMP/err")"
[[ $(apps) == Phux.app && $(marker "$APPS/Phux.app") == third ]] || fail "update: $(apps)"

# Someone else's bundle of that name is not this app: it stays, untouched.
make_app "$APPS" "Phux Rune.app" com.example.other theirs
release Phux.app fourth
installer >/dev/null 2>"$TMP/err" || fail "install beside an unrelated app: $(cat "$TMP/err")"
[[ $(apps) == $'Phux Rune.app\nPhux.app' ]] || fail "apps beside an unrelated one: $(apps)"
[[ $(identifier "$APPS/Phux Rune.app") == com.example.other && $(marker "$APPS/Phux Rune.app") == theirs ]] \
  || fail "an unrelated app was changed"
[[ $(marker "$APPS/Phux.app") == fourth ]] || fail "not updated beside an unrelated app"
codesign --verify --strict "$APPS/Phux Rune.app" || fail "an unrelated app was changed"
rm -rf "$APPS/Phux Rune.app"

# --- a release from before the rename -----------------------------------------
# Its archive holds "Phux Rune.app", and that build updates itself only from
# that path: it keeps the name, and the install it replaces is not retired.
rm -rf "$APPS/Phux.app"
: > "$SERVED/registered"
make_app "$APPS" "Phux Rune.app" sh.phux.rune earlier
release "Phux Rune.app" fifth
installer --verbose >"$TMP/out" 2>"$TMP/err" || fail "archive with the earlier name: $(cat "$TMP/err")"
[[ $(apps) == "Phux Rune.app" ]] || fail "earlier archive: $(apps)"
[[ $(marker "$APPS/Phux Rune.app") == fifth ]] || fail "earlier archive not installed"
[[ -x "$APPS/Phux Rune.app/Contents/MacOS/phux-rune" ]] || fail "not at the path that build updates from"
[[ $(identifier "$APPS/Phux Rune.app") == sh.phux.rune ]] || fail "identifier changed"
codesign --verify --deep --strict "$APPS/Phux Rune.app" || fail "the installed bundle's seal broke"
grep -Fxq -- "-f $APPS/Phux Rune.app" "$SERVED/registered" || fail "not registered: $(cat "$SERVED/registered")"
if grep -Fq removed "$TMP/err"; then fail "an earlier release retired an app: $(cat "$TMP/err")"; fi
grep -Fxq "Phux is installed. Open Phux from $(cd "$APPS" && pwd -P)." "$TMP/out" \
  || fail "last line: $(cat "$TMP/out")"

# Someone else's bundle of that name is never replaced by it.
make_app "$APPS" "Phux Rune.app" com.example.other theirs
refused 'refusing to replace an unrelated'
[[ $(apps) == "Phux Rune.app" && $(marker "$APPS/Phux Rune.app") == theirs ]] \
  || fail "a refused install changed an unrelated app"

# The first release named Phux.app then takes over from the earlier install.
make_app "$APPS" "Phux Rune.app" sh.phux.rune fifth
release Phux.app fifth
installer >/dev/null 2>"$TMP/err" || fail "the renamed release: $(cat "$TMP/err")"
[[ $(apps) == Phux.app && $(marker "$APPS/Phux.app") == fifth ]] || fail "the renamed release: $(apps)"

# The release that carries the rename: its archive keeps the earlier directory
# name so older installs can unpack it, and the bundle inside is named Phux. It
# is installed as Phux.app and retires the earlier install, leaving one app.
rm -rf "$APPS/Phux.app"
make_app "$APPS" "Phux Rune.app" sh.phux.rune earlier
rm -rf "$TMP/pack"; mkdir -p "$TMP/pack"
make_app "$TMP/pack" "Phux Rune.app" sh.phux.rune carried
/usr/libexec/PlistBuddy -c 'Add :CFBundleName string Phux' "$TMP/pack/Phux Rune.app/Contents/Info.plist"
codesign --force --sign - "$TMP/pack/Phux Rune.app" 2>/dev/null || fail "could not reseal the carried bundle"
serve "Phux Rune.app"
installer >/dev/null 2>"$TMP/err" || fail "the release carrying the rename: $(cat "$TMP/err")"
[[ $(apps) == Phux.app && $(marker "$APPS/Phux.app") == carried ]] || fail "the carried release: $(apps)"
codesign --verify --deep --strict "$APPS/Phux.app" || fail "the carried bundle's seal broke"
make_app "$APPS" Phux.app sh.phux.rune fifth

# --- refusals, with the install untouched ------------------------------------
release Phux.app sixth
make_app "$TMP/pack" "Phux Rune.app" sh.phux.rune sixth
serve Phux.app "Phux Rune.app"
refused 'more than one app'
rm -rf "$TMP/pack/Phux Rune.app"
make_app "$TMP/pack" Other.app sh.phux.rune sixth
serve Other.app
refused 'unexpected archive member'
make_app "$TMP/pack" Phux.app com.example.other sixth
serve Phux.app
refused 'the archive is not Phux'
make_app "$TMP/pack" Phux.app sh.phux.rune sixth
printf 'tampered\n' > "$TMP/pack/Phux.app/Contents/Resources/marker"
serve Phux.app
refused 'signature does not verify'
[[ $(apps) == Phux.app && $(marker "$APPS/Phux.app") == fifth ]] || fail "a refused install changed the app"

# An unrelated Phux.app is never replaced, and the earlier app beside it stays.
release Phux.app seventh
make_app "$APPS" Phux.app com.example.other theirs
make_app "$APPS" "Phux Rune.app" sh.phux.rune earlier
refused 'refusing to replace an unrelated'
[[ $(marker "$APPS/Phux.app") == theirs && $(marker "$APPS/Phux Rune.app") == earlier ]] \
  || fail "a refused install changed the Applications folder"
[[ -z "$(find "$APPS" -name '.phux-desktop-install.*' ! -name '*.lock')" ]] || fail "install litter"
echo "install --app macOS checks passed"
