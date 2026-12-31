#!/usr/bin/env bash
# Prove the packer is the release tarball, and that install.sh accepts it.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# shellcheck source=install/lib/test-install-system-path.sh
source "$ROOT/install/lib/test-install-system-path.sh"
system_path_without_minisign "$TMP/system"

# install.sh appends to the invoking shell's profile; keep that out of the real home.
export HOME="$TMP/home"
unset ZDOTDIR XDG_CONFIG_HOME
# Never offer the host's systemd a service.
export PHUX_NO_SERVICE=1

INSTALLER_SH="$(command -v dash || echo /bin/sh)"
VERSION=v9.8.7
TARGET=x86_64-unknown-linux-gnu
STAGE="phux-${VERSION}-${TARGET}"

write_curl() {
  cat > "$1" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
url=""
out=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    -o) out=$2; shift 2 ;;
    -fsSL|-fsSLI|-f|-s|-S|-L|-I|-q) shift ;;
    -w) shift 2 ;;
    http*) url=$1; shift ;;
    *) shift ;;
  esac
done
case "$url" in
  *.sha256) src="$INSTALL_FIXTURE/${STAGE}.tar.gz.sha256" ;;
  *) src="$INSTALL_FIXTURE/${STAGE}.tar.gz" ;;
esac
cp "$src" "$out"
EOF
  chmod 755 "$1"
}

members() {
  tar -tzf "$1" | sed 's|/$||' | grep -v '^$' | sort -u
}

assert_current_members() {
  local archive=$1
  local got expected
  got="$(members "$archive")"
  expected="$(printf '%s\n' \
    "$STAGE" \
    "$STAGE/phux" \
    "$STAGE/phux-mcp" \
    "$STAGE/README.md" \
    "$STAGE/LICENSE" \
    "$STAGE/NOTICE" \
    "$STAGE/THIRD-PARTY-NOTICES.md" | sort)"
  if [[ $got != "$expected" ]]; then
    printf 'packed members drifted from the release contract\n got:\n%s\n expected:\n%s\n' \
      "$got" "$expected" >&2
    exit 1
  fi
}

install_archive() {
  local fixture=$1
  local dest=$2
  mkdir -p "$dest" "$TMP/fake-bin"
  STAGE="$STAGE" write_curl "$TMP/fake-bin/curl"
  PATH="$TMP/fake-bin:$SYSTEM_PATH" INSTALL_FIXTURE="$fixture" STAGE="$STAGE" \
    "$INSTALLER_SH" "$ROOT/scripts/install.sh" --version "$VERSION" --os linux --arch x86_64 \
      --install-dir "$dest" >/dev/null
  grep -Fxq ok "$dest/phux"
  cmp "$dest/phux-mcp" "${3:-$ROOT/packaging/phux-mcp}" >/dev/null
}

BINS="$TMP/bins"
mkdir -p "$BINS"
printf 'ok\n' > "$BINS/phux"
chmod 755 "$BINS/phux"

PACKED="$TMP/packed"
mkdir "$PACKED"
bash "$ROOT/packaging/pack-release.sh" \
  --id "$VERSION" --target "$TARGET" --bin-dir "$BINS" --out-dir "$PACKED"
assert_current_members "$PACKED/${STAGE}.tar.gz"
grep -Eq '^[0-9a-f]{64}  '"${STAGE}.tar.gz"'$' "$PACKED/${STAGE}.tar.gz.sha256"
install_archive "$PACKED" "$TMP/from-packer"

# A docs-dir missing LICENSE must fail at pack time, not at a stranger's curl | sh.
MISSING="$TMP/missing-docs"
mkdir "$MISSING"
cp "$ROOT/README.md" "$MISSING/README.md"
if bash "$ROOT/packaging/pack-release.sh" \
  --id "$VERSION" --target "$TARGET" --bin-dir "$BINS" --out-dir "$TMP/should-fail" \
  --docs-dir "$MISSING" 2>"$TMP/missing.err"; then
  echo "packer accepted a docs-dir with no LICENSE" >&2
  exit 1
fi
grep -Fq 'missing release doc' "$TMP/missing.err"

# A binary that has the Blood engine ships its notice, or is not packed.
ENGINE="$TMP/engine"
mkdir -p "$ENGINE/bins" "$ENGINE/docs"
printf 'ok\0write.blood:91\0' > "$ENGINE/bins/phux"
chmod 755 "$ENGINE/bins/phux"
bash "$ROOT/packaging/pack-release.sh" \
  --id "$VERSION" --target "$TARGET" --bin-dir "$ENGINE/bins" --out-dir "$ENGINE/out"
tar -xOzf "$ENGINE/out/${STAGE}.tar.gz" "$STAGE/THIRD-PARTY-NOTICES.md" > "$TMP/packed-notices"
grep -Fqx 'Copyright (c) 2026 Anomaly' "$TMP/packed-notices"
cp "$ROOT/README.md" "$ROOT/LICENSE" "$ROOT/NOTICE" "$ENGINE/docs/"
sed '/^## Blood (MIT)$/,/^---$/d' "$ROOT/THIRD-PARTY-NOTICES.md" > "$ENGINE/docs/THIRD-PARTY-NOTICES.md"
if bash "$ROOT/packaging/pack-release.sh" \
  --id "$VERSION" --target "$TARGET" --bin-dir "$ENGINE/bins" --out-dir "$ENGINE/refused" \
  --docs-dir "$ENGINE/docs" 2>"$TMP/engine.err"; then
  echo "packer shipped the Blood engine without its notice" >&2
  exit 1
fi
grep -Fq 'has no Blood notice' "$TMP/engine.err"
[[ ! -e "$ENGINE/refused/${STAGE}.tar.gz" ]]

# A build of a channel that does not say which one it is would update to stable.
SHA=0123456789abcdef0123456789abcdef01234567
mkdir -p "$TMP/named"
pack_named() { # VERSION: pack a phux that says VERSION as the blood build of SHA
  cat > "$TMP/named/phux" <<EOF
#!/bin/sh
case "\$1" in
  --version) echo "phux $1" ;;
  --capabilities) echo '{"schema_version":2}' ;;
  mcp) echo '["tool"]' ;;
esac
EOF
  chmod 755 "$TMP/named/phux"
  bash "$ROOT/packaging/pack-release.sh" --id "blood.$SHA" --target "$TARGET" \
    --bin-dir "$TMP/named" --out-dir "$TMP/named/out" --smoke
}
pack_named "9.8.7+blood.0123456"
for version in 9.8.7 9.8.7+next.0123456 9.8.7+blood.7654321; do
  if pack_named "$version" 2>"$TMP/named.err"; then
    echo "packer accepted $version as the blood build of $SHA" >&2
    exit 1
  fi
  grep -Fq "does not say that it is blood.$SHA" "$TMP/named.err"
done

# Historical dual-license tarball (<=v0.35.0) must still install.
OLD="$TMP/old"
mkdir -p "$OLD/$STAGE"
printf 'ok\n' > "$OLD/$STAGE/phux"
printf 'ok\n' > "$OLD/$STAGE/phux-mcp"
chmod 755 "$OLD/$STAGE/phux" "$OLD/$STAGE/phux-mcp"
printf 'readme\n' > "$OLD/$STAGE/README.md"
printf 'mit\n' > "$OLD/$STAGE/LICENSE-MIT"
printf 'apache\n' > "$OLD/$STAGE/LICENSE-APACHE"
tar -czf "$OLD/${STAGE}.tar.gz" -C "$OLD" "$STAGE"
(
  cd "$OLD"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "${STAGE}.tar.gz" > "${STAGE}.tar.gz.sha256"
  else
    shasum -a 256 "${STAGE}.tar.gz" > "${STAGE}.tar.gz.sha256"
  fi
)
install_archive "$OLD" "$TMP/from-old" "$OLD/$STAGE/phux-mcp"

# A stranger file is still refused.
HOSTILE="$TMP/hostile"
mkdir -p "$HOSTILE/$STAGE"
printf 'ok\n' > "$HOSTILE/$STAGE/phux"
printf 'ok\n' > "$HOSTILE/$STAGE/phux-mcp"
chmod 755 "$HOSTILE/$STAGE/phux" "$HOSTILE/$STAGE/phux-mcp"
printf 'readme\n' > "$HOSTILE/$STAGE/README.md"
printf 'x\n' > "$HOSTILE/$STAGE/LICENSE"
printf 'pwn\n' > "$HOSTILE/$STAGE/payload.sh"
tar -czf "$HOSTILE/${STAGE}.tar.gz" -C "$HOSTILE" "$STAGE"
(
  cd "$HOSTILE"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "${STAGE}.tar.gz" > "${STAGE}.tar.gz.sha256"
  else
    shasum -a 256 "${STAGE}.tar.gz" > "${STAGE}.tar.gz.sha256"
  fi
)
if install_archive "$HOSTILE" "$TMP/from-hostile" 2>"$TMP/hostile.err"; then
  echo "installer accepted an unexpected archive member" >&2
  exit 1
fi
grep -Fq 'unexpected archive member' "$TMP/hostile.err"

echo "packer contract tests passed"
