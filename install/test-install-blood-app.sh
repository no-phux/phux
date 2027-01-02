#!/usr/bin/env bash
# scripts/install.sh --app: the desktop app is installed with the channel's CLI, which names it, and what
# must be refused is, on next and blood and from a numbered release. The network is a fake curl serving $SERVED by basename; HOME
# is a temp directory. The archives are packed by packaging/blood-desktop/bundle.sh.
set -euo pipefail
channel=next
export PHUX_NO_SERVICE=1
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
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
# As the real one: what was chosen, or else the first by name.
cat > "$TMP/bin/xdg-mime" <<'MIME'
#!/bin/sh
if [ "$1" = default ]; then echo "$2" > "$SERVED/links"; exit; fi
if [ -f "$SERVED/links" ]; then cat "$SERVED/links"; exit; fi
for entry in "$XDG_DATA_HOME"/applications/sh.phux.*.desktop; do
  if [ -f "$entry" ]; then basename "$entry"; exit; fi
done
MIME
printf '#!/bin/sh\n' > "$TMP/bin/update-desktop-database"
chmod 755 "$TMP/bin/"*
# shellcheck source=install/lib/test-install-host-cli.sh
source "$ROOT/install/lib/test-install-host-cli.sh"
installer_without_host_cli "$TMP/install.sh"

fail() { echo "FAIL: $*" >&2; exit 1; }
installer() {
  PATH="$TMP/bin:/usr/bin:/bin" "$SH" "$TMP/install.sh" --os linux --arch x86_64 \
    --install-dir "$TMP/cli" --no-modify-path --app --channel blood "$@"
}
refused() {
  local message="$1"
  shift
  if installer "$@" >"$TMP/out" 2>"$TMP/err"; then fail "accepted: $*"; fi
  grep -Fq -- "$message" "$TMP/err" || fail "expected '$message', got: $(cat "$TMP/err")"
}
sha() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | awk '{ print $1 }'; }

# The commits that the channel's fixture names: the CLI's and the app's.
commit="$(jq -r .products.phux.sha "$ROOT/packaging/release-manifest/$channel.json")"
app_commit="$(jq -r '.products["phux-blood"].sha' "$ROOT/packaging/release-manifest/$channel.json")"
mkdir -p "$TMP/build"
# It puts nothing aside itself, and says so as a real one does (`on_linux_one_entry_of_the_menu_is_phux`).
printf '#!/bin/sh\n# blood\n[ "$*" != "update --after" ] || echo "desktop:  the older one went"\n' > "$TMP/build/phux"
chmod 755 "$TMP/build/"*
bash "$ROOT/packaging/pack-release.sh" --id "$channel.$commit" --target "$TARGET" --bin-dir "$TMP/build" \
  --out-dir "$SERVED" >/dev/null 2>&1
jq --indent 2 --arg digest "$(sha "$SERVED/phux-$channel.$commit-$TARGET.tar.gz")" \
  ".products.phux.artifacts[\"$TARGET\"].sha256 = \$digest" \
  "$ROOT/packaging/release-manifest/$channel.json" > "$SERVED/$channel.json"

# MARKER [BUILD [EXIT]]: an app whose program carries the marker.
serve() {
  local app="$TMP/pack/phux-blood"
  rm -rf "$app"
  mkdir -p "$app/lib"
  printf '#!/bin/sh\n# %s\necho "phux-blood 1.2.3"\nexit %s\n' "$1" "${3:-0}" > "$app/phux-blood"
  chmod 755 "$app/phux-blood"
  echo "${2:-$channel.$app_commit}" > "$app/phux-build"
  cp "$ROOT/packaging/blood-desktop/sh.phux.blood.desktop" "$app/"
  echo library > "$app/lib/libwgpu_native.so"
  echo png > "$app/sh.phux.blood.png"
  bash "$ROOT/packaging/blood-desktop/bundle.sh" pack "$app" "$channel.$app_commit" "$TARGET" "$SERVED" >/dev/null
}
app="$XDG_DATA_HOME/phux-blood"

# The app before this one, with its menu entry.
echo rust > "$XDG_DATA_HOME/phux-rune/phux-rune"
echo rust > "$XDG_DATA_HOME/applications/sh.phux.rune.desktop"

# Until the channel has the app, nothing changes, the CLI included.
cp "$SERVED/$channel.json" "$TMP/channel.json"
jq --indent 2 'del(.products["phux-blood"])' "$TMP/channel.json" > "$SERVED/$channel.json"
refused "the $channel channel has no desktop app yet; nothing was installed"
cp "$TMP/channel.json" "$SERVED/$channel.json"
refused "the $channel channel has no desktop app for $TARGET yet; nothing was installed"
[[ ! -e $TMP/cli/phux && ! -e $app ]] || fail "a refused install left something"

serve first
out="$(installer --dry-run)"
grep -Fxq "url: https://github.com/no-phux/phux/releases/download/$channel/phux-desktop-$channel.$app_commit-$TARGET.tar.gz" <<<"$out" \
  || fail "plan: $out"
[[ ! -e $app ]] || fail "a plan installed the app"
# That was asked for as blood, which a person may also have set.
installer --dry-run 2>&1 >/dev/null | grep -Fxq 'the blood channel is called next now; this installs from next' || fail "did not say what blood is"
grep -Fxq 'channel: next' <<<"$(PHUX_CHANNEL=blood PATH="$TMP/bin:/usr/bin:/bin" "$SH" "$TMP/install.sh" --os linux --arch x86_64 \
  --install-dir "$TMP/cli" --dry-run 2>/dev/null)" || fail "PHUX_CHANNEL=blood"

installer >"$TMP/out" 2>"$TMP/err" || fail "install: $(cat "$TMP/err")"
grep -q first "$app/phux-blood" && [[ -f $app/lib/libwgpu_native.so ]] || fail "the app is not whole"
grep -q blood "$TMP/cli/phux" || fail "no CLI of the channel"
[[ "$(cat "$TMP/cli/.phux-channel")" == "$channel" ]] || fail "the CLI does not follow the channel"
grep -Fq 'Phux is installed. Open Phux from your apps' "$TMP/out" || fail "last line: $(cat "$TMP/out")"
# The SHA-256 alone is said, in one line, and not when minisign checked the signature too.
if ! PATH="$TMP/bin:/usr/bin:/bin" command -v minisign >/dev/null; then
  [[ "$(tail -n 1 "$TMP/out")" == 'minisign is not installed, so the downloads were checked by their SHA-256'* ]] || fail "did not say what was not checked: $(cat "$TMP/out")"
fi
entry="$XDG_DATA_HOME/applications/sh.phux.blood.desktop"
grep -Fxq 'Name=Phux' "$entry" || fail "menu entry: $(cat "$entry")"
grep -Fxq "Exec=\"$(cd "$app" && pwd -P)/phux-blood\" %U" "$entry" || fail "menu entry: $(cat "$entry")"
[[ "$(cat "$TMP/cli/.phux-blood-app")" == "$(cd "$XDG_DATA_HOME" && pwd -P)" ]] || fail "phux update cannot find the app"
grep -Fq 'the older one went' "$TMP/err" || fail "what the CLI did is not said: $(cat "$TMP/err")"
# The installer itself leaves the files of the older app alone.
[[ "$(cat "$XDG_DATA_HOME/phux-rune/phux-rune" "$XDG_DATA_HOME/applications/sh.phux.rune.desktop")" == $'rust\nrust' ]] \
  || fail "the older app changed"
grep -Fxq 'MimeType=x-scheme-handler/phux;' "$entry" || fail "menu entry: $(cat "$entry")"

serve second
installer >/dev/null 2>"$TMP/err" || fail "reinstall: $(cat "$TMP/err")"
grep -q second "$app/phux-blood" || fail "not replaced"

serve wrong-build "$channel.$(printf '0%.0s' {1..40})"
refused 'holds another build'
serve no-library "$channel.$app_commit" 127
refused 'does not run here'
# A Linux without its libraries gets all of them at once, with the command that installs them.
printf '#!/bin/sh\nprintf "\\tlibxcb.so.1 => not found\\n\\tlibharfbuzz.so.0 => not found\\n"\n' > "$TMP/bin/ldd"
printf '#!/bin/sh\n' > "$TMP/bin/apt-get"
chmod 755 "$TMP/bin/ldd" "$TMP/bin/apt-get"
refused 'missing: libxcb.so.1, libharfbuzz.so.0. Run `sudo apt install '
rm "$TMP/bin/ldd" "$TMP/bin/apt-get"
serve tampered
echo x >> "$SERVED/phux-desktop-$channel.$app_commit-$TARGET.tar.gz"
refused 'checksum mismatch'
serve linked
ln -s /etc/passwd "$TMP/pack/phux-blood/link"
stem="phux-desktop-$channel.$app_commit-$TARGET"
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

# A numbered release: the app has the CLI's version, and is named by it.
release="v$(jq -r .products.phux.version "$ROOT/packaging/release-manifest/stable.json")"
export HOME="$TMP/stable home" XDG_DATA_HOME="$TMP/stable data"
mkdir -p "$HOME"
bash "$ROOT/packaging/pack-release.sh" --id "$release" --target "$TARGET" --bin-dir "$TMP/build" \
  --out-dir "$SERVED" >/dev/null 2>&1
jq --indent 2 --arg digest "$(sha "$SERVED/phux-$release-$TARGET.tar.gz")" \
  ".products.phux.artifacts[\"$TARGET\"].sha256 = \$digest" \
  "$ROOT/packaging/release-manifest/stable.json" > "$SERVED/stable.json"
stable() {
  PATH="$TMP/bin:/usr/bin:/bin" "$SH" "$TMP/install.sh" --os linux --arch x86_64 \
    --install-dir "$TMP/stable cli" --no-modify-path --app "$@" >"$TMP/out" 2>"$TMP/err"
}
pack_stable() {
  serve stable "$1"
  bash "$ROOT/packaging/blood-desktop/bundle.sh" pack "$TMP/pack/phux-blood" "$release" "$TARGET" "$SERVED" >/dev/null
}
stable --dry-run || fail "stable plan: $(cat "$TMP/err")"
grep -Fxq "url: https://github.com/no-phux/phux/releases/download/$release/phux-desktop-$release-$TARGET.tar.gz" "$TMP/out" \
  || fail "stable plan: $(cat "$TMP/out")"
pack_stable v0.0.1
if stable; then fail "took another release's app"; fi
grep -Fq 'holds another build' "$TMP/err" || fail "another release's app: $(cat "$TMP/err")"
pack_stable "$release"
stable || fail "stable install: $(cat "$TMP/err")"
[[ "$(cat "$XDG_DATA_HOME/phux-blood/phux-build")" == "$release" ]] || fail "not the release's app"
[[ -x "$TMP/stable cli/phux" && -f "$TMP/stable cli/.phux-blood-app" ]] || fail "phux update cannot find the stable app"
echo "desktop app install test passed"
