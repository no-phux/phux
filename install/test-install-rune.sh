#!/usr/bin/env bash
# scripts/install.sh --app, through dash where the host has it: reading the
# update feed, the Linux install transaction, the menu entry, and what must be
# refused. The network is a fake curl. A macOS install needs macOS, so this
# covers that path only as a dry run; test-install-app-macos.sh installs there.
set -euo pipefail
# Never offer the host's systemd a service.
export PHUX_NO_SERVICE=1 PHUX_NO_REPO=1
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
SH="$(command -v dash || echo /bin/sh)"
BASE=https://github.com/no-phux/phux/releases/download
VERSION=0.1.0-alpha.9
ARCHIVE="phux-rune-$VERSION-linux-x86_64.tar.gz"
STEM="${ARCHIVE%.tar.gz}"
export HOME="$TMP/home" SHELL=/bin/zsh XDG_DATA_HOME="$TMP/data"
unset PHUX_CHANNEL PHUX_INSTALL_DIR PHUX_DESKTOP_APPLICATIONS_DIR PHUX_REQUIRE_SIGNATURE
mkdir -p "$HOME/.local/bin" "$TMP/bin" "$TMP/served" "$TMP/pack"
export SERVED="$TMP/served"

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
chmod 755 "$TMP/bin/curl"
# The desktop's handler tools, recording what they were asked.
for tool in xdg-mime update-desktop-database; do
  printf '#!/bin/sh\necho "%s $*" >> "$SERVED/handler"\n' "$tool" > "$TMP/bin/$tool"
  chmod 755 "$TMP/bin/$tool"
done

fail() { echo "FAIL: $*" >&2; exit 1; }
installer() {
  PATH="${TEST_PATH:-$TMP/bin:/usr/bin:/bin}" "$SH" "${TEST_SCRIPT:-$ROOT/scripts/install.sh}" \
    --os linux --arch x86_64 --app "$@"
}
refused() {
  local message="$1"
  shift
  if installer "$@" >"$TMP/out" 2>"$TMP/err"; then fail "accepted: $*"; fi
  grep -Fq -- "$message" "$TMP/err" || fail "expected '$message', got: $(cat "$TMP/err")"
}
sha() { (shasum -a 256 "$1" 2>/dev/null || sha256sum "$1") | cut -d' ' -f1; }

# A release of MARKER: the binary reports REPORTED and carries the marker.
pack() {
  local marker="$1" reported="${2:-$VERSION}" dir="$TMP/pack/$STEM"
  rm -rf "$dir"
  mkdir -p "$dir"
  printf '#!/bin/sh\n# %s\necho "phux-rune %s"\n' "$marker" "$reported" > "$dir/phux-rune"
  chmod 755 "$dir/phux-rune"
  printf '#!/bin/sh\necho "tmd 0.2.0"\n' > "$dir/tmd"
  chmod 755 "$dir/tmd"
  printf 'tmd license\n' > "$dir/tmd-LICENSE.txt"
  printf 'tmd notices\n' > "$dir/tmd-THIRD-PARTY-NOTICES.md"
  printf 'tmd 0.2.0\n' > "$dir/tmd-VERSION.txt"
  printf '%s\n' "$VERSION" > "$dir/phux-rune.release"
  printf 'license\n' > "$dir/LICENSE"
  printf 'notice\n' > "$dir/NOTICE"
  printf 'ofl\n' > "$dir/Inter-OFL.txt"
  printf 'ofl\n' > "$dir/JetBrainsMono-OFL.txt"
  printf 'ofl\n' > "$dir/PaperMono-OFL.txt"
  cp "$ROOT/clients/rune/packaging/sh.phux.rune.desktop" "$dir/"
  printf 'png' > "$dir/sh.phux.rune.png"
}
serve() {
  tar -C "$TMP/pack" -czf "$SERVED/$ARCHIVE" "$STEM"
  feed "$(sha "$SERVED/$ARCHIVE")" "${1:-$VERSION}"
}
# DIGEST VERSION [none]: `none` drops the arm64 Linux target, as feeds from
# before its builds do.
feed() {
  local arm digest
  digest="$(printf 'd%.0s' {1..64})"
  arm=",
    \"aarch64-unknown-linux-gnu\": {
      \"sha256\": \"$digest\",
      \"size\": 7
    }"
  [[ "${3:-}" != none ]] || arm=""
  cat > "$SERVED/rune.json" <<EOF
{
  "schema": 1,
  "version": "$2",
  "sha": "$(printf 'a%.0s' {1..40})",
  "protocol": "3.4",
  "targets": {
    "aarch64-apple-darwin": {
      "sha256": "$(printf 'b%.0s' {1..64})",
      "size": 7
    },
    "x86_64-unknown-linux-gnu": {
      "sha256": "$1",
      "size": 7
    }$arm
  }
}
EOF
}

# The app finds this CLI, so the installer leaves it alone.
printf '#!/bin/sh\n' > "$HOME/.local/bin/phux"
chmod 755 "$HOME/.local/bin/phux"

# --- a plan -------------------------------------------------------------------
# --rune, the flag's earlier name, is the same request.
pack first
serve
out="$(PATH="$TMP/bin:/usr/bin:/bin" "$SH" "$ROOT/scripts/install.sh" --dry-run --os darwin --arch arm64 --rune)"
grep -Fxq "url: $BASE/rune-v$VERSION/phux-rune-$VERSION-macos-arm64.zip" <<<"$out" || fail "macOS url: $out"
grep -Fxq "sha256: $(printf 'b%.0s' {1..64})" <<<"$out" || fail "macOS digest: $out"
grep -Fxq 'product: rune' <<<"$out" || fail "macOS product: $out"
out="$(installer --dry-run)"
grep -Fxq "url: $BASE/rune-v$VERSION/$ARCHIVE" <<<"$out" || fail "Linux url: $out"
out="$(PATH="$TMP/bin:/usr/bin:/bin" "$SH" "$ROOT/scripts/install.sh" --dry-run --os linux --arch arm64 --rune)"
grep -Fxq "url: $BASE/rune-v$VERSION/phux-rune-$VERSION-linux-aarch64.tar.gz" <<<"$out" || fail "arm64 Linux url: $out"
grep -Fxq "sha256: $(printf 'd%.0s' {1..64})" <<<"$out" || fail "arm64 Linux digest: $out"

# --- an install ---------------------------------------------------------------
TEST_PATH="$TMP/bin:$HOME/.local/bin:/usr/bin:/bin" installer >"$TMP/out" 2>"$TMP/err" || fail "install: $(cat "$TMP/err")"
bundle="$XDG_DATA_HOME/phux-rune"
grep -q first "$bundle/phux-rune" || fail "binary not installed"
for file in phux-rune.release LICENSE NOTICE Inter-OFL.txt JetBrainsMono-OFL.txt PaperMono-OFL.txt \
  tmd tmd-LICENSE.txt tmd-THIRD-PARTY-NOTICES.md tmd-VERSION.txt; do
  [[ -f "$bundle/$file" ]] || fail "$file not installed"
done
[[ "$("$bundle/tmd" --version)" == "tmd 0.2.0" ]] || fail "bundled viewer does not run"
# One plain line; the SHA-256-only check is a detail for --verbose.
[[ ! -s $TMP/err ]] || fail "a default install said more: $(cat "$TMP/err")"
grep -Fxq 'Phux is installed. Open Phux from your apps (or run `phux-rune`).' "$TMP/out" \
  || fail "last line: $(cat "$TMP/out")"
[[ -L "$HOME/.local/bin/phux-rune" ]] || fail "no launcher"
[[ "$("$HOME/.local/bin/phux-rune")" == "phux-rune $VERSION" ]] || fail "launcher does not run"
entry="$XDG_DATA_HOME/applications/sh.phux.rune.desktop"
real="$(cd "$bundle" && pwd -P)"
grep -Fxq "Exec=\"$real/phux-rune\" %u" "$entry" || fail "Exec: $(cat "$entry")"
grep -Fxq "Name=Phux" "$entry" || fail "Name: $(cat "$entry")"
[[ $(grep -c '^Name=' "$entry") == 1 ]] || fail "one Name: $(cat "$entry")"
grep -Fxq "MimeType=x-scheme-handler/phux;" "$entry" || fail "MimeType: $(cat "$entry")"
grep -Fxq "update-desktop-database $XDG_DATA_HOME/applications" "$SERVED/handler" \
  || fail "desktop database: $(cat "$SERVED/handler")"
grep -Fxq "xdg-mime default sh.phux.rune.desktop x-scheme-handler/phux" "$SERVED/handler" \
  || fail "phux:// handler: $(cat "$SERVED/handler")"
grep -Fxq "Icon=$real/sh.phux.rune.png" "$entry" || fail "Icon: $(cat "$entry")"

# An update replaces everything; nothing is left beside it.
pack second
serve
installer --verbose >/dev/null 2>"$TMP/err" || fail "update: $(cat "$TMP/err")"
grep -Fq 'without its release signature' "$TMP/err" || fail "--verbose must say the signature went unchecked"
grep -q second "$bundle/phux-rune" || fail "not updated"
[[ -z "$(find "$XDG_DATA_HOME" -name '.phux-desktop-install*')" ]] || fail "install litter"

# --desktop is the same request.
PATH="$TMP/bin:/usr/bin:/bin" "$SH" "$ROOT/scripts/install.sh" --os linux --arch x86_64 --desktop --verbose \
  >/dev/null 2>"$TMP/err" || fail "--desktop: $(cat "$TMP/err")"
grep -Fq "installed Phux $VERSION" "$TMP/err" || fail "--desktop did not install the app: $(cat "$TMP/err")"

# A launcher outside PATH or shadowed by a different binary is not a bare command.
for path in "$TMP/bin:/usr/bin:/bin" "$TMP/bin:$HOME/.local/bin:/usr/bin:/bin"; do
  if [[ $path == *"$HOME/.local/bin"* ]]; then
    printf '#!/bin/sh\nexit 1\n' > "$TMP/bin/phux-rune"
    chmod +x "$TMP/bin/phux-rune"
  fi
  TEST_PATH="$path" installer >"$TMP/out" 2>"$TMP/err" || fail "shadowed install: $(cat "$TMP/err")"
  grep -Fq "$real/phux-rune" "$TMP/out" || fail "unreachable command: $(cat "$TMP/out")"
  rm -f "$TMP/bin/phux-rune"
done

# --- refusals, with the install untouched ------------------------------------
pack third
serve
feed "$(printf 'c%.0s' {1..64})" "$VERSION"
refused 'checksum mismatch'
pack third 0.0.1
serve
refused 'not version'
pack third
printf 'x' > "$TMP/pack/$STEM/extra"
serve
refused 'unexpected archive member'
pack third
ln -s /etc/passwd "$TMP/pack/$STEM/NOTICE.link"
serve
refused 'not links'
pack third
serve 0.1.0-beta.1
refused 'invalid Phux app version'

# --- signatures ---------------------------------------------------------------

# With minisign on PATH the signed sidecar outranks the unsigned feed. A fake
# drives the installer's side; the real one proves the invocation below.
pack signed
serve
digest="$(sha "$SERVED/$ARCHIVE")"
printf '%s  %s\n' "$digest" "$ARCHIVE" > "$SERVED/$ARCHIVE.sha256"
printf 'signature\n' > "$SERVED/$ARCHIVE.sha256.minisig"
mkdir -p "$TMP/sig-bin"
export CALLS="$TMP/minisign-calls"
cat > "$TMP/sig-bin/minisign" <<'EOF'
#!/bin/sh
printf 'minisign %s\n' "$*" >> "$CALLS"
exit "${MINISIGN_STATUS:-0}"
EOF
chmod 755 "$TMP/sig-bin/minisign"
SIG_PATH="$TMP/bin:$TMP/sig-bin:/usr/bin:/bin"
MINISIGN_STATUS=1 TEST_PATH="$SIG_PATH" refused 'is not signed by a phux release key'
feed "$(printf 'c%.0s' {1..64})" "$VERSION"
TEST_PATH="$SIG_PATH" refused "the signed checksum for $ARCHIVE is $digest"
feed "$digest" "$VERSION"
rm "$SERVED/$ARCHIVE.sha256.minisig"
TEST_PATH="$SIG_PATH" refused 'an unsigned release is never installed'
PHUX_REQUIRE_SIGNATURE=1 refused 'PHUX_REQUIRE_SIGNATURE=1 but minisign is not on PATH'
grep -q second "$bundle/phux-rune" || fail "a refused update changed the install"

printf 'signature\n' > "$SERVED/$ARCHIVE.sha256.minisig"
TEST_PATH="$SIG_PATH" installer >/dev/null 2>"$TMP/err" || fail "signed install: $(cat "$TMP/err")"
grep -q signed "$bundle/phux-rune" || fail "not installed from the signed release"
grep -Fq 'minisign -V -H -q -P RWTJVmT0UFkQn2Zw' "$CALLS" || fail "the signature must be checked, prehashed, against the release key"

# CI sets PHUX_TEST_REAL_MINISIGN=1 and provides minisign, so this never
# silently skips there.
real="$(command -v minisign || true)"
if [[ -z $real && ${PHUX_TEST_REAL_MINISIGN:-0} == 1 ]]; then
  fail "PHUX_TEST_REAL_MINISIGN=1 but minisign is not on PATH"
fi
if [[ -n $real ]]; then
  mkdir -p "$TMP/real-sig-bin" "$TMP/keys"
  ln -s "$real" "$TMP/real-sig-bin/minisign"
  REAL_PATH="$TMP/bin:$TMP/real-sig-bin:/usr/bin:/bin"
  minisign -G -W -p "$TMP/keys/test.pub" -s "$TMP/keys/test.key" >/dev/null
  minisign -S -s "$TMP/keys/test.key" -m "$SERVED/$ARCHIVE.sha256" \
    -x "$SERVED/$ARCHIVE.sha256.minisig" </dev/null >/dev/null
  # A host that rewrites the assets can sign, but not with a release key.
  TEST_PATH="$REAL_PATH" refused 'is not signed by a phux release key'
  # The same installer trusting that key accepts it, and refuses a tampered sidecar.
  key="$(sed -n 2p "$TMP/keys/test.pub")"
  sed "s|^RELEASE_KEYS=.*|RELEASE_KEYS='$key'|" "$ROOT/scripts/install.sh" > "$TMP/install-testkey.sh"
  TEST_SCRIPT="$TMP/install-testkey.sh" TEST_PATH="$REAL_PATH" installer >/dev/null 2>"$TMP/err" \
    || fail "a real signature: $(cat "$TMP/err")"
  printf '%s  %s\n' "$(printf 'd%.0s' {1..64})" "$ARCHIVE" > "$SERVED/$ARCHIVE.sha256"
  TEST_SCRIPT="$TMP/install-testkey.sh" TEST_PATH="$REAL_PATH" refused 'is not signed by a phux release key'
fi

mkdir -p "$TMP/other/phux-rune"
pack third
serve
refused 'unrelated' --applications-dir "$TMP/other"
refused 'combine with --app' --desktop --channel next
refused 'combine with --app' --channel next
refused 'combine with --app' --channel blood
refused 'combine with --app' --version 1.2.3
# A feed from before arm64 Linux builds names no digest for it.
feed "$(printf 'c%.0s' {1..64})" "$VERSION" none
if PATH="$TMP/bin:/usr/bin:/bin" "$SH" "$ROOT/scripts/install.sh" --os linux --arch arm64 --rune >/dev/null 2>"$TMP/err"; then
  fail "installed for arm64 Linux"
fi
grep -Fq 'no Phux app digest for aarch64-unknown-linux-gnu' "$TMP/err" || fail "arm64: $(cat "$TMP/err")"

# With no CLI anywhere the plan installs one first. The installer also looks
# at fixed host paths (has_cli), so a machine with a Homebrew or system phux
# has a CLI here and this case cannot be staged on it.
rm "$HOME/.local/bin/phux"
host_cli=""
for candidate in /opt/homebrew/bin/phux /usr/local/bin/phux /usr/bin/phux; do
  [ ! -x "$candidate" ] || host_cli="$candidate"
done
if [ -z "$host_cli" ]; then
  cp "$ROOT/packaging/release-manifest/stable.json" "$SERVED/stable.json"
  out="$(PATH="$TMP/bin:/usr/bin:/bin" "$SH" "$ROOT/scripts/install.sh" --dry-run --os linux --arch x86_64 --rune 2>/dev/null)"
  grep -Fxq 'product: phux' <<<"$out" || fail "no CLI plan: $out"
  grep -Fxq 'product: rune' <<<"$out" || fail "no app plan: $out"
fi
echo "install --app checks passed"
