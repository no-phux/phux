# shellcheck shell=bash
# shellcheck disable=SC2154 # archive and the digests are test-install.sh's
# Sourced by test-install.sh after its installing section: a release's
# signature, with minisign and without (ADR-0178).
[[ $HOME == "$TMP"/* ]] || { echo "source this from install/test-install.sh" >&2; exit 1; }

# With minisign on PATH the signed sidecar must verify and agree with the
# manifest. A fake minisign drives the installer's side; the real one, when
# the host has it, proves the invocation against real signatures below.
mkdir -p "$TMP/sig-bin"
cat > "$TMP/sig-bin/minisign" <<'EOF'
#!/bin/sh
printf 'minisign %s\n' "$*" >> "$CALLS"
exit "${MINISIGN_STATUS:-0}"
EOF
chmod 755 "$TMP/sig-bin/minisign"
SIG_PATH="$TMP/sig-bin:$SYSTEM_PATH"
printf 'signature\n' > "$SERVED/$archive.sha256.minisig"
: > "$CALLS"
TEST_PATH="$SIG_PATH" install_to "$TMP/signed" >/dev/null 2>"$TMP/err" || fail "signed install: $(cat "$TMP/err")"
grep -Fq "$archive.sha256.minisig" "$CALLS" || fail "a signed install must fetch the signature"
grep -Fq "minisign -V -H -q -P RWTJVmT0UFkQn2Zw" "$CALLS" || fail "the signature is checked, prehashed only, against the release key"
# The manifest's own signature: stable only warns without one, lts refuses.
grep -Fq 'the stable release manifest is not signed' "$TMP/err" || fail "an unsigned stable manifest warns"
lts_plan() { TEST_PATH="$SIG_PATH" refused "$1" --dry-run --os darwin --arch arm64 --channel lts; }
lts_plan 'the lts release manifest is not signed by a phux release key'
printf 'signature\n' > "$SERVED/lts.json.minisig"
TEST_PATH="$SIG_PATH" plan --channel lts >/dev/null 2>"$TMP/err" || fail "a signed lts manifest: $(cat "$TMP/err")"
grep -Fq 'lts.json.minisig' "$CALLS" || fail "the lts manifest signature is fetched"
MINISIGN_STATUS=1 lts_plan 'the lts release manifest is not signed by a phux release key'
rm "$SERVED/lts.json.minisig"
MINISIGN_STATUS=1 TEST_PATH="$SIG_PATH" refused 'is not signed by a phux release key' \
  --os linux --arch x86_64 --install-dir "$TMP/badsig"
mutate stable ".products.phux.artifacts[\"$TARGET\"].sha256 = (\"0\" * 64)"
TEST_PATH="$SIG_PATH" refused "the signed checksum for $archive is $digest_stable" \
  --os linux --arch x86_64 --install-dir "$TMP/badsig"
mutate stable ".products.phux.artifacts[\"$TARGET\"].sha256 = \"$digest_stable\""
rm "$SERVED/$archive.sha256.minisig"
TEST_PATH="$SIG_PATH" refused 'an unsigned release is never installed' \
  --os linux --arch x86_64 --install-dir "$TMP/badsig"
PHUX_REQUIRE_SIGNATURE=1 refused 'PHUX_REQUIRE_SIGNATURE=1 but minisign is not on PATH' \
  --os linux --arch x86_64 --install-dir "$TMP/badsig"
# Only 1 and 0 mean anything; another value refuses rather than guessing.
PHUX_REQUIRE_SIGNATURE=false refused 'PHUX_REQUIRE_SIGNATURE must be 1' \
  --os linux --arch x86_64 --install-dir "$TMP/badsig"
[[ ! -e $TMP/badsig/phux ]] || fail "a refused signature installed"

# CI sets PHUX_TEST_REAL_MINISIGN=1 and provides minisign, so these
# real-signature checks never silently skip there.
real="$(command -v minisign || true)"
if [[ -z $real && ${PHUX_TEST_REAL_MINISIGN:-0} == 1 ]]; then
  fail "PHUX_TEST_REAL_MINISIGN=1 but minisign is not on PATH"
fi
if [[ -n $real ]]; then
  mkdir -p "$TMP/real-sig-bin" "$TMP/keys"
  ln -s "$real" "$TMP/real-sig-bin/minisign"
  minisign -G -W -p "$TMP/keys/test.pub" -s "$TMP/keys/test.key" >/dev/null
  minisign -S -s "$TMP/keys/test.key" -m "$SERVED/$archive.sha256" -x "$SERVED/$archive.sha256.minisig" </dev/null >/dev/null
  # A genuine signature from a key the installer does not embed is refused.
  TEST_PATH="$TMP/real-sig-bin:$SYSTEM_PATH" refused 'is not signed by a phux release key' \
    --os linux --arch x86_64 --install-dir "$TMP/badsig"
  # The same installer trusting that key accepts it, and refuses a tampered sidecar.
  sed "s|^RELEASE_KEYS=.*|RELEASE_KEYS='$(sed -n 2p "$TMP/keys/test.pub")'|" "$ROOT/scripts/install.sh" > "$TMP/install-testkey.sh"
  PATH="$TMP/bin:$TMP/real-sig-bin:$SYSTEM_PATH" "$SH" "$TMP/install-testkey.sh" \
    --os linux --arch x86_64 --install-dir "$TMP/real-signed" >/dev/null 2>"$TMP/err" \
    || fail "a real signature: $(cat "$TMP/err")"
  printf '%s  %s\n' "$digest_next" "$archive" > "$SERVED/$archive.sha256"
  if PATH="$TMP/bin:$TMP/real-sig-bin:$SYSTEM_PATH" "$SH" "$TMP/install-testkey.sh" \
    --os linux --arch x86_64 --install-dir "$TMP/badsig" >/dev/null 2>&1; then
    fail "a tampered sidecar passed a real signature check"
  fi
  printf '%s  %s\n' "$digest_stable" "$archive" > "$SERVED/$archive.sha256"
  rm "$SERVED/$archive.sha256.minisig"
  # A real manifest signature vouches for exactly those bytes.
  minisign -S -s "$TMP/keys/test.key" -m "$SERVED/lts.json" -x "$SERVED/lts.json.minisig" </dev/null >/dev/null
  PATH="$TMP/bin:$TMP/real-sig-bin:$SYSTEM_PATH" "$SH" "$TMP/install-testkey.sh" \
    --dry-run --os darwin --arch arm64 --channel lts >/dev/null 2>"$TMP/err" \
    || fail "a real manifest signature: $(cat "$TMP/err")"
  mutate lts '.generated_at = "2027-01-01T00:00:00Z"'
  if PATH="$TMP/bin:$TMP/real-sig-bin:$SYSTEM_PATH" "$SH" "$TMP/install-testkey.sh" \
    --dry-run --os darwin --arch arm64 --channel lts >/dev/null 2>&1; then
    fail "a tampered lts manifest passed a real signature check"
  fi
  rm "$SERVED/lts.json.minisig"
fi
