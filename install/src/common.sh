#!/bin/sh
# Install phux, and with --app the Phux desktop app, from a verified release
# (ADR-0176). Served verbatim at https://phux.sh/install. POSIX sh: Debian and
# Ubuntu pipe it to dash, which rejects `set -o pipefail` and `printf %q`.
set -eu

RELEASES=https://github.com/no-phux/phux/releases/download
# minisign keys a release checksum may be signed by (ADR-0178): current
# (9F105950F46456C9), then next (B9E437599627DC6A). One line, kept equal to
# RELEASE_KEYS in crates/phux-client-runtime/src/release/signature.rs by a test.
RELEASE_KEYS='RWTJVmT0UFkQn2Zw1mG2cIcm5O/9kLuffefLpHw3vwhWAxgn/gcsoxiX RWRq3CeWWTfkuYUoONcL0LsC/L3BYav/SIeHRPDMauxHAZnrUd+UoYU1'

phux_message() (
  label="$1"
  shift
  if [ -z "${NO_COLOR:-}" ] && [ "${TERM:-}" != dumb ] && [ -t 2 ]; then
    case "$label" in error) style=31 ;; warn) style=33 ;; ok) style=32 ;; *) style=36 ;; esac
    printf '\033[1mphux\033[0m: \033[%sm%s\033[0m: %s\n' "$style" "$label" "$*" >&2
  else
    printf 'phux: %s: %s\n' "$label" "$*" >&2
  fi
)
die() {
  phux_message error "$*"
  exit 1
}
# A step worth knowing about only with --verbose: versions, places, checks.
detail() {
  [ "${verbose:-0}" -eq 0 ] || phux_message "$@"
}

usage() {
  cat <<'EOF'
Usage: curl -fsSL https://phux.sh/install | sh -s -- [options]

Installs phux and phux-mcp. With --app, installs Phux, the desktop
app (Apple silicon macOS 14+, or x86_64 or arm64 GNU/Linux), and the CLI
only when none is found.

  --channel <stable|latest|next|blood|lts>
                                  Release channel (default: stable, or $PHUX_CHANNEL).
                                  lts is the promoted long-term-support release; blood is
                                  next on the Blood terminal engine.
  --version <X.Y.Z>               Pin a stable release (vX.Y.Z also accepted).
  --revision <sha>                Pin a next or blood build by its 40-character commit.
  --sha256 <hex>                  Expected digest of a pinned artifact, instead of its sidecar.
  --install-dir <dir>             Where phux, phux-mcp and the phux-rune launcher go
                                  (default: $PHUX_INSTALL_DIR, or ~/.local/bin).
  --no-modify-path                Leave the shell profile alone (also $PHUX_NO_MODIFY_PATH=1).
  --no-repo                       On Debian, Ubuntu, Fedora and RHEL, install the release
                                  archive instead of adding phux's apt or dnf repository
                                  (also $PHUX_NO_REPO=1). The repository is the default for
                                  the stable channel, so phux updates with the system.
  --service, --no-service         On Linux, run (or skip) `phux service install` without
                                  asking: a systemd user unit plus linger, so sessions
                                  survive logout and reboot. Default: ask on a terminal,
                                  install otherwise (also $PHUX_NO_SERVICE=1).
  --app                           Install the Phux desktop app from its own feed; takes no
                                  pin. With --channel blood, install Phux Blood, the app on
                                  Blood, beside it, and the blood channel's CLI.
  --desktop                       The same as --app.
  --applications-dir <dir>        Desktop destination (default: /Applications if writable,
                                  else ~/Applications on macOS; $XDG_DATA_HOME or
                                  ~/.local/share on Linux; also $PHUX_DESKTOP_APPLICATIONS_DIR).
  --os <darwin|linux>, --arch <arm64|x86_64>
                                  Override platform detection.
  --dry-run                       Print what would be downloaded and where it would go.
  --verbose                       Also say what was installed where, and how it was checked.
  --help                          Show this help.

With minisign on PATH, the release checksum's signature, and the channel
manifest's (required on lts), are verified against the phux release keys. Set PHUX_REQUIRE_SIGNATURE=1 to refuse to install
without that check (0, the default, falls back to the SHA-256 alone).
EOF
}

# PATH for reading: ~ for HOME. Not for a command line; shell_quote is.
pretty_path() {
  # shellcheck disable=SC2088 # a ~ to read, never expanded
  case "${HOME:-}:$1" in
    ?*:"${HOME:-}"/*) printf '~/%s' "${1#"$HOME"/}" ;;
    *) printf '%s' "$1" ;;
  esac
}

# POSIX stand-in for `printf %q`: bare when no shell treats a character
# specially, otherwise single-quoted.
shell_quote() {
  case "$1" in
    '' | *[!A-Za-z0-9_./:@%+=-]*) printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")" ;;
    *) printf '%s' "$1" ;;
  esac
}

# Whether all of VALUE, one line, matches the extended regex PATTERN.
matches() {
  case "$1" in *'
'*) return 1 ;; esac
  printf '%s\n' "$1" | LC_ALL=C grep -Eq "^($2)\$"
}
SEMVER='(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)'

# --- downloads and digests ---------------------------------------------------

# GitHub's releases/download sometimes answers one asset with a 5xx for hours
# while its API still serves the same bytes, so a release file that fails is
# fetched once more through the API. Digests and signatures are checked as
# before, so the second source adds no trust.
API_RELEASES=https://api.github.com/repos/no-phux/phux/releases

# Fetch URL into FILE, sending the header ACCEPT when given. A stalled
# transfer (under 1 KiB/s for a minute) aborts instead of hanging.
fetch_to() {
  if command -v curl >/dev/null 2>&1; then
    if [ -n "${3:-}" ]; then
      curl -fsSL --proto =https --connect-timeout 10 --speed-limit 1024 --speed-time 60 --retry 2 \
        -H "$3" "$1" -o "$2"
    else
      curl -fsSL --proto =https --connect-timeout 10 --speed-limit 1024 --speed-time 60 --retry 2 \
        "$1" -o "$2"
    fi
  elif command -v wget >/dev/null 2>&1; then
    if [ -n "${3:-}" ]; then
      wget -q --timeout=60 --tries=2 --header="$3" -O "$2" "$1"
    else
      wget -q --timeout=60 --tries=2 -O "$2" "$1"
    fi
  else
    die "curl or wget is required to download a release"
  fi
}

download() {
  fetch_to "$1" "$2" || download_from_api "$1" "$2"
}

# The API's copy of the release asset at URL, into FILE.
download_from_api() {
  phux_message info "GitHub did not serve ${1##*/}; fetching it through the GitHub API"
  api_url="$(api_asset_url "$1" "${2}.release")" || return 1
  fetch_to "$api_url" "$2" 'Accept: application/octet-stream'
}

# Print the API URL that downloads the release asset at URL, looking its
# release up into the scratch file LOOKUP. Only a numeric asset of this
# repository's releases qualifies.
api_asset_url() {
  api_path="${1#"${RELEASES}/"}"
  [ "$api_path" != "$1" ] || return 1
  api_tag="${api_path%%/*}"
  api_name="${api_path#*/}"
  matches "$api_tag" '[A-Za-z0-9][A-Za-z0-9._+-]*' || return 1
  matches "$api_name" '[A-Za-z0-9][A-Za-z0-9._+-]*' || return 1
  fetch_to "${API_RELEASES}/tags/${api_tag}" "$2" 'Accept: application/vnd.github+json' || return 1
  tr ',{}[]' '\n\n\n\n\n' < "$2" | LC_ALL=C awk -v name="$api_name" -v prefix="${API_RELEASES}/assets/" '
    { sub(/^[ \t]+/, ""); sub(/[ \t]+$/, "") }
    index($0, "\"url\":") == 1 { url = $0; sub(/^"url": *"/, "", url); sub(/"$/, "", url); next }
    index($0, "\"name\":") == 1 {
      asset = $0; sub(/^"name": *"/, "", asset); sub(/"$/, "", asset)
      if (asset == name && index(url, prefix) == 1 && substr(url, length(prefix) + 1) ~ /^[0-9]+$/) {
        print url; found = 1; exit
      }
    }
    END { exit !found }
  '
}

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{ print $1 }'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{ print $1 }'
  else
    die "sha256sum or shasum is required to verify a release"
  fi
}

# The trust gate: nothing is unpacked unless FILE hashes to EXPECTED.
verify_sha256() {
  actual="$(sha256_of "$1")"
  [ "$actual" = "$2" ] \
    || die "checksum mismatch for $(basename "$1"): expected $2, downloaded $actual; nothing was installed"
}

# The digest a sha256sum-format SIDECAR publishes for NAME, and only NAME.
sidecar_digest() {
  digest="$(awk -v name="$2" '{ sub(/^\*/, "", $2) } $2 == name { print $1; exit }' "$1")"
  matches "$digest" '[0-9a-f]{64}' || die "$(basename "$1") does not cover $2"
  printf '%s\n' "$digest"
}

# --- the channel manifest ----------------------------------------------------

# Flatten the rendered manifest (two-space indent, one member per line, no
# arrays, restricted strings) into `dotted.path=value` lines. Anything else
# fails closed.
manifest_flat() {
  LC_ALL=C awk '
    function fail(why) { print "release manifest line " NR ": " why > "/dev/stderr"; bad = 1; exit 1 }
    closed { fail("content after the document") }
    NR == 1 { if ($0 != "{") fail("expected an object"); next }
    /^ *"[A-Za-z0-9_-]+": \{$/ {
      match($0, /"[^"]+"/); path[++depth] = substr($0, RSTART + 1, RLENGTH - 2); next
    }
    /^ *"[A-Za-z0-9_-]+": ("[A-Za-z0-9._:\/+-]*"|[0-9]+),?$/ {
      line = $0; sub(/^ */, "", line); sub(/,$/, "", line)
      at = index(line, "\": "); value = substr(line, at + 3); gsub(/"/, "", value)
      prefix = ""; for (i = 1; i <= depth; i++) prefix = prefix path[i] "."
      print prefix substr(line, 2, at - 2) "=" value; next
    }
    /^ *\},?$/ { if (depth == 0) closed = 1; else depth--; next }
    { fail("unrecognized line") }
    END { if (!bad && !closed) { print "release manifest is truncated" > "/dev/stderr"; exit 1 } }
  ' "$1"
}

manifest_value() {
  awk -v key="$2" 'index($0, key "=") == 1 { print substr($0, length(key) + 2); exit }' "$1"
}

# Fetch channels/NAME.json and flatten it into FLAT.
fetch_manifest() {
  url="${RELEASES}/channels/$1.json"
  raw="${2}.json"
  if command -v curl >/dev/null 2>&1; then
    { curl -fsSL --proto =https --connect-timeout 10 --max-time 30 --max-filesize 1048576 --retry 2 \
      "$url" -o "$raw" || download_from_api "$url" "$raw"; } \
      || die "could not download the $1 release manifest ($url); retry, or pin a release"
  else
    download "$url" "$raw" || die "could not download the $1 release manifest ($url)"
  fi
  [ "$(wc -c < "$raw")" -le 1048576 ] || die "the $1 release manifest exceeds 1 MiB"
  manifest_flat "$raw" > "$2" || die "the $1 release manifest is malformed"
}

# Fetch, flatten and check CHANNEL's manifest into FLAT, once per run.
load_manifest() {
  [ ! -s "$2" ] || return 0
  fetch_manifest "$1" "$2"
  [ "$(manifest_value "$2" schema_version)" = 1 ] \
    || die "the $1 release manifest has an unsupported schema; update this installer"
  [ "$(manifest_value "$2" channel)" = "$1" ] || die "the $1 release manifest names another channel"
  verify_manifest_signature "$1" "${2}.json"
}

# With minisign on PATH, CHANNEL's manifest RAW must carry a release-key
# signature (channels/CHANNEL.json.minisig). lts refuses without one; the
# others only warn, since older manifests were published unsigned.
# Without minisign, verify_signature applies PHUX_REQUIRE_SIGNATURE later.
verify_manifest_signature() {
  command -v minisign >/dev/null 2>&1 || return 0
  if download "${RELEASES}/channels/$1.json.minisig" "${2}.minisig" 2>/dev/null \
    && signed_by_release_key "$2" "${2}.minisig"; then
    return 0
  fi
  [ "$1" != lts ] || die "the lts release manifest is not signed by a phux release key; nothing was installed"
  phux_message warn "the $1 release manifest is not signed by a phux release key; relying on the signed checksum"
}

# Whether the channel publishes commits rather than numbered releases.
tracks_commits() {
  case "$channel" in next | blood) return 0 ;; *) return 1 ;; esac
}

# Set build_id (a commit when the channel tracks them, else the version) and build_sha256 for
# PRODUCT on TARGET: from PIN and PIN_SHA256 when pinned, otherwise from the
# manifest, whose digest is then the one expected.
resolve() {
  if [ -n "$3" ]; then
    build_id="$3"
    build_sha256="$4"
    return
  fi
  load_manifest "$channel" "${work}/manifest"
  key="products.$1"
  version_found="$(manifest_value "${work}/manifest" "${key}.version")"
  [ -n "$version_found" ] || die "no $1 release is published on the $channel channel yet"
  matches "$version_found" "$SEMVER" || die "the manifest names an invalid $1 version"
  sha_found="$(manifest_value "${work}/manifest" "${key}.sha")"
  matches "$sha_found" '[0-9a-f]{40}' || die "the manifest names an invalid $1 commit"
  build_sha256="$(manifest_value "${work}/manifest" "${key}.artifacts.$2.sha256")"
  matches "$build_sha256" '[0-9a-f]{64}' || die "the manifest publishes no $1 digest for $2"
  if tracks_commits; then build_id="$sha_found"; else build_id="$version_found"; fi
}

# The one naming rule (ADR-0176 decision 1). Sets asset_stem, asset_name,
# asset_url and sidecar_url for PRODUCT's build_id on TARGET.
name_asset() {
  if tracks_commits; then
    release="$channel" asset_stem="$1-${channel}.${build_id}-$2"
  else
    release="v${build_id}" asset_stem="$1-v${build_id}-$2"
  fi
  asset_name="${asset_stem}.tar.gz"
  asset_url="${RELEASES}/${release}/${asset_name}"
  sidecar_url="${asset_url}.sha256"
}

# Whether a release key signed SIDECAR with SIGNATURE. -H accepts only the
# prehashed signatures CI makes, the same rule phux update enforces.
signed_by_release_key() {
  for key in $RELEASE_KEYS; do
    minisign -V -H -q -P "$key" -m "$1" -x "$2" >/dev/null 2>&1 && return 0
  done
  return 1
}

# With minisign on PATH, the asset's signed sidecar is the trust root: it
# must verify against RELEASE_KEYS and agree with the expected digest, or
# supply it. Without minisign the SHA-256 alone is checked, unless
# PHUX_REQUIRE_SIGNATURE=1 makes that a refusal (ADR-0178 decision 5).
verify_signature() {
  case "${PHUX_REQUIRE_SIGNATURE:-0}" in
    0 | 1) ;;
    *) die "PHUX_REQUIRE_SIGNATURE must be 1 (require a signature) or 0; nothing was installed" ;;
  esac
  if ! command -v minisign >/dev/null 2>&1; then
    [ "${PHUX_REQUIRE_SIGNATURE:-0}" = 0 ] \
      || die "PHUX_REQUIRE_SIGNATURE=1 but minisign is not on PATH; nothing was installed"
    detail info "minisign not found; checking the SHA-256 without its release signature"
    return 0
  fi
  download "${asset_url}.sha256" "${work}/signed.sha256" \
    || die "could not download the checksum for ${asset_name}; nothing was installed"
  download "${asset_url}.sha256.minisig" "${work}/signed.sha256.minisig" \
    || die "could not download the signature for ${asset_name}; an unsigned release is never installed"
  signed_by_release_key "${work}/signed.sha256" "${work}/signed.sha256.minisig" \
    || die "the checksum for ${asset_name} is not signed by a phux release key; nothing was installed"
  signed="$(sidecar_digest "${work}/signed.sha256" "$asset_name")"
  if [ -z "$build_sha256" ]; then
    build_sha256="$signed"
  elif [ "$signed" != "$build_sha256" ]; then
    die "the signed checksum for ${asset_name} is ${signed}, not ${build_sha256}; nothing was installed"
  fi
}

# Download PRODUCT's asset for TARGET into the work directory and verify it.
# $1 is what to say when it is not there.
fetch_verified() {
  download "$asset_url" "${work}/${asset_name}" \
    || die "${1:-could not download ${asset_name}}; nothing was installed"
  verify_signature
  if [ -z "$build_sha256" ]; then
    download "$sidecar_url" "${work}/sidecar" \
      || die "could not download the checksum for ${asset_name}; nothing was installed"
    build_sha256="$(sidecar_digest "${work}/sidecar" "$asset_name")"
  fi
  verify_sha256 "${work}/${asset_name}" "$build_sha256"
}

print_plan() {
  printf 'product: %s\nchannel: %s\nurl: %s\n' "$1" "$channel" "$asset_url"
  if [ -n "$build_sha256" ]; then echo "sha256: ${build_sha256}"; else echo "sidecar: ${sidecar_url}"; fi
  echo "destination: $2"
}

trap_signals() {
  trap 'exit 129' HUP
  trap 'exit 130' INT
  trap 'exit 143' TERM
}
