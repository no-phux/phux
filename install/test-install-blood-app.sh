#!/usr/bin/env bash
# scripts/install.sh --app --channel blood: Phux Blood goes beside an installed Phux, with the channel's
# CLI, and what must be refused is. The network is a fake curl serving $SERVED by basename; HOME
# is a temp directory. The archives are packed by packaging/blood-desktop/bundle.sh.
set -euo pipefail
export PHUX_NO_SERVICE=1
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# shellcheck source=install/lib/test-install-system-path.sh
source "$ROOT/install/lib/test-install-system-path.sh"
system_path_without_minisign "$TMP/system"
SH="$(command -v dash || echo /bin/sh)"
TARGET=x86_64-unknown-linux-gnu
export HOME="$TMP/home" SERVED="$TMP/served" XDG_DATA_HOME="$TMP/data" SHELL=/bin/sh
unset PHUX_CHANNEL PHUX_INSTALL_DIR PHUX_DESKTOP_APPLICATIONS_DIR PHUX_REQUIRE_SIGNATURE
mkdir -p "$HOME" "$TMP/bin" "$SERVED" "$TMP/cli" "$XDG_DATA_HOME/phux-rune" "$XDG_DATA_HOME/applications"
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
# As the real one: what was chosen for the type, or else the first by name that takes it.
cat > "$TMP/bin/xdg-mime" <<'MIME'
#!/bin/sh
chosen="$SERVED/default-$(echo "$3" | tr / -)"
if [ "$1" = default ]; then echo "$2" > "$chosen"; exit; fi
if [ -f "$chosen" ]; then cat "$chosen"; exit; fi
for entry in "$XDG_DATA_HOME"/applications/*.desktop; do
  if grep -q "$3" "$entry"; then basename "$entry"; exit; fi
done
MIME
printf '#!/bin/sh\n' > "$TMP/bin/update-desktop-database"
chmod 755 "$TMP/bin/"*
# shellcheck source=install/lib/test-install-host-cli.sh
source "$ROOT/install/lib/test-install-host-cli.sh"
installer_without_host_cli "$TMP/install.sh"

fail() { echo "FAIL: $*" >&2; exit 1; }
installer() {
  PATH="$TMP/bin:$SYSTEM_PATH" "$SH" "$TMP/install.sh" --os linux --arch x86_64 \
    --install-dir "$TMP/cli" --no-modify-path --app --channel blood "$@"
}
refused() {
  local message="$1"
  shift
  if installer "$@" >"$TMP/out" 2>"$TMP/err"; then fail "accepted: $*"; fi
  grep -Fq -- "$message" "$TMP/err" || fail "expected '$message', got: $(cat "$TMP/err")"
}
sha() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | awk '{ print $1 }'; }

# The commits that the blood fixture names: the CLI's and the app's.
commit="$(jq -r .products.phux.sha "$ROOT/packaging/release-manifest/blood.json")"
app_commit="$(jq -r '.products["phux-blood"].sha' "$ROOT/packaging/release-manifest/blood.json")"
mkdir -p "$TMP/build"
printf '#!/bin/sh\n# blood\n' > "$TMP/build/phux"
chmod 755 "$TMP/build/"*
bash "$ROOT/packaging/pack-release.sh" --id "blood.$commit" --target "$TARGET" --bin-dir "$TMP/build" \
  --out-dir "$SERVED" >/dev/null 2>&1
jq --indent 2 --arg digest "$(sha "$SERVED/phux-blood.$commit-$TARGET.tar.gz")" \
  ".products.phux.artifacts[\"$TARGET\"].sha256 = \$digest" \
  "$ROOT/packaging/release-manifest/blood.json" > "$SERVED/blood.json"

# MARKER [BUILD [EXIT]]: an app whose program carries the marker.
serve() {
  local app="$TMP/pack/phux-blood"
  rm -rf "$app"
  mkdir -p "$app/lib"
  printf '#!/bin/sh\n# %s\necho "phux-blood 1.2.3"\nexit %s\n' "$1" "${3:-0}" > "$app/phux-blood"
  chmod 755 "$app/phux-blood"
  echo "${2:-blood.$app_commit}" > "$app/phux-build"
  cp "$ROOT/packaging/blood-desktop/sh.phux.blood.desktop" "$app/"
  echo library > "$app/lib/libwgpu_native.so"
  echo png > "$app/sh.phux.blood.png"
  bash "$ROOT/packaging/blood-desktop/bundle.sh" pack "$app" "blood.$app_commit" "$TARGET" "$SERVED" >/dev/null
}
app="$XDG_DATA_HOME/phux-blood"

# Phux, the other app, with its menu entry, and a file manager.
echo rust > "$XDG_DATA_HOME/phux-rune/phux-rune"
echo 'MimeType=x-scheme-handler/phux;' > "$XDG_DATA_HOME/applications/sh.phux.rune.desktop"
echo 'MimeType=inode/directory;' > "$XDG_DATA_HOME/applications/the.files.desktop"

# Until the channel has the app, nothing changes, the CLI included.
cp "$SERVED/blood.json" "$TMP/blood.json"
jq --indent 2 'del(.products["phux-blood"])' "$TMP/blood.json" > "$SERVED/blood.json"
refused "the blood channel has no Phux Blood yet; nothing was installed"
cp "$TMP/blood.json" "$SERVED/blood.json"
refused "the blood channel has no Phux Blood for $TARGET yet; nothing was installed"
[[ ! -e $TMP/cli/phux && ! -e $app ]] || fail "a refused install left something"

serve first
out="$(installer --dry-run)"
grep -Fxq "url: https://github.com/no-phux/phux/releases/download/blood/phux-desktop-blood.$app_commit-$TARGET.tar.gz" <<<"$out" \
  || fail "plan: $out"
[[ ! -e $app ]] || fail "a plan installed the app"

installer >"$TMP/out" 2>"$TMP/err" || fail "install: $(cat "$TMP/err")"
grep -q first "$app/phux-blood" && [[ -f $app/lib/libwgpu_native.so ]] || fail "the app is not whole"
grep -q blood "$TMP/cli/phux" || fail "no CLI of the channel"
[[ "$(cat "$TMP/cli/.phux-channel")" == blood ]] || fail "the CLI does not follow the channel"
grep -Fq 'Phux Blood is installed. Open Phux Blood from your apps' "$TMP/out" || fail "last line: $(cat "$TMP/out")"
# The SHA-256 alone is said, in one line.
[[ "$(tail -n 1 "$TMP/out")" == 'minisign is not installed, so the downloads were checked by their SHA-256'* ]] || fail "did not say what was not checked: $(cat "$TMP/out")"
entry="$XDG_DATA_HOME/applications/sh.phux.blood.desktop"
grep -Fxq 'Name=Phux Blood' "$entry" || fail "menu entry: $(cat "$entry")"
grep -Fxq "Exec=\"$(cd "$app" && pwd -P)/phux-blood\" %U" "$entry" || fail "menu entry: $(cat "$entry")"
[[ "$(cat "$TMP/cli/.phux-blood-app")" == "$(cd "$XDG_DATA_HOME" && pwd -P)" ]] || fail "phux update cannot find the app"
# Phux keeps its files, its entry and the phux:// links.
[[ "$(cat "$XDG_DATA_HOME/phux-rune/phux-rune" "$XDG_DATA_HOME/applications/sh.phux.rune.desktop")" == $'rust\nMimeType=x-scheme-handler/phux;' ]] \
  || fail "the installed Phux changed"
grep -Fxq 'MimeType=x-scheme-handler/phux;inode/directory;' "$entry" || fail "menu entry: $(cat "$entry")"
[[ "$("$TMP/bin/xdg-mime" query default x-scheme-handler/phux)" == sh.phux.rune.desktop ]] || fail "took the links from Phux"
# It is offered for folders, which the file manager goes on opening.
[[ "$("$TMP/bin/xdg-mime" query default inode/directory)" == the.files.desktop ]] || fail "took the folders from the file manager"

serve second
installer >/dev/null 2>"$TMP/err" || fail "reinstall: $(cat "$TMP/err")"
grep -q second "$app/phux-blood" || fail "not replaced"

# With minisign, both downloads need a signature, and nothing is said of the SHA-256.
mkdir "$TMP/sig-bin"
printf '#!/bin/sh\nexit "${MINISIGN_STATUS:-0}"\n' > "$TMP/sig-bin/minisign"
chmod 755 "$TMP/sig-bin/minisign"
serve signed
signed() { SYSTEM_PATH="$TMP/sig-bin:$SYSTEM_PATH" "$@"; }
signed refused 'an unsigned release is never installed'
for archive in "$SERVED"/*.tar.gz; do echo signature > "$archive.sha256.minisig"; done
MINISIGN_STATUS=1 signed refused 'is not signed by a phux release key'
grep -q second "$app/phux-blood" || fail "a refused signature changed the app"
signed installer >"$TMP/out" 2>"$TMP/err" || fail "signed install: $(cat "$TMP/err")"
grep -q signed "$app/phux-blood" || fail "not installed from the signed release"
! grep -Fq 'minisign is not installed' "$TMP/out" || fail "said that minisign is not there: $(cat "$TMP/out")"
rm "$SERVED"/*.minisig
serve second
installer >/dev/null 2>"$TMP/err" || fail "reinstall: $(cat "$TMP/err")"

serve wrong-build "blood.$(printf '0%.0s' {1..40})"
refused 'holds another build'
serve no-library "blood.$app_commit" 127
refused 'does not run here'
# A Linux without its libraries gets all of them at once, with the command that installs them.
printf '#!/bin/sh\nprintf "\\tlibxcb.so.1 => not found\\n\\tlibharfbuzz.so.0 => not found\\n"\n' > "$TMP/bin/ldd"
printf '#!/bin/sh\n' > "$TMP/bin/apt-get"
chmod 755 "$TMP/bin/ldd" "$TMP/bin/apt-get"
refused 'missing: libxcb.so.1, libharfbuzz.so.0. Run `sudo apt install '
rm "$TMP/bin/ldd" "$TMP/bin/apt-get"
serve tampered
echo x >> "$SERVED/phux-desktop-blood.$app_commit-$TARGET.tar.gz"
refused 'checksum mismatch'
serve linked
ln -s /etc/passwd "$TMP/pack/phux-blood/link"
stem="phux-desktop-blood.$app_commit-$TARGET"
mkdir "$TMP/pack/$stem" && cp -RP "$TMP/pack/phux-blood" "$TMP/pack/$stem/"
tar -czf "$SERVED/$stem.tar.gz" -C "$TMP/pack" "$stem"
(cd "$SERVED" && echo "$(sha "$stem.tar.gz")  $stem.tar.gz" > "$stem.tar.gz.sha256")
refused 'contains a link'
grep -q second "$app/phux-blood" || fail "a refused archive changed the app"
serve elsewhere
installer --applications-dir "$TMP/my apps" >/dev/null 2>"$TMP/err" || fail "elsewhere: $(cat "$TMP/err")"
[[ -f "$TMP/my apps/phux-blood/phux-build" && "$(cat "$TMP/cli/.phux-blood-app")" == "$(cd "$TMP/my apps" && pwd -P)" ]] \
  || fail "phux update cannot find an app that was put elsewhere"
rm "$app/phux-build"
serve third
refused 'refusing to replace an unrelated'
refused 'do not combine with --app' --revision "$commit"
[[ -z "$(find "$XDG_DATA_HOME" -name '.phux-desktop-install*')" ]] || fail "scratch directories stay"
echo "Phux Blood install test passed"
