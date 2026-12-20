#!/usr/bin/env bash
# Give developer builds one macOS privacy identity that survives a rebuild.
#
# macOS keys a privacy grant (Full Disk Access, Screen Recording,
# Accessibility) to a code identity. The linker's ad hoc signature is the
# hash of the build, so every rebuild is a new identity: the grant is lost
# and System Settings gains another row. Signing with a local certificate
# under a fixed identifier makes the identity "this identifier, signed by this
# certificate", which a rebuild does not change.
#
# Usage: sign-dev-macos.sh FILE...
#   FILE is a phux or phux-mcp executable; a staged copy named `.phux.new` or
#   `.phux-mcp.new` counts as the same. Sign the staged copy, before it
#   replaces an installed binary a server may be running.
#
# Identity: $PHUX_DEV_CODESIGN_IDENTITY (a name or SHA-1 from
# `security find-identity -v -p codesigning`; `-` keeps the ad hoc signature),
# else the first "Apple Development" identity in the keychain, else the ad hoc
# signature stays. No hardened runtime, so a debugger still attaches, and no
# timestamp server, so it works offline. Never fails the build: when signing
# does not work the binary keeps its ad hoc signature. Does nothing off macOS.
set -uo pipefail

[[ "$(uname -s)" == Darwin ]] || exit 0
[[ $# -gt 0 ]] || { echo 'Usage: sign-dev-macos.sh FILE...' >&2; exit 2; }

# A locked keychain can raise a password dialog; do not wait on it for ever.
sign_timeout_seconds=30

identifier_for() {
    local name
    name="$(basename "$1")"
    name="${name#.}"
    name="${name%.new}"
    case "$name" in
        phux) echo sh.phux.server.dev ;;
        phux-mcp) echo sh.phux.mcp.dev ;;
        *) return 1 ;;
    esac
}

choose_identity() {
    if [[ -n "${PHUX_DEV_CODESIGN_IDENTITY:-}" ]]; then
        echo "$PHUX_DEV_CODESIGN_IDENTITY"
        return
    fi
    # The SHA-1 names one certificate even when two share a common name.
    security find-identity -v -p codesigning 2>/dev/null |
        awk '/"Apple Development/ { print $2; exit }'
}

# Sign a copy and move it into place, so a failed or interrupted codesign
# leaves FILE exactly as the linker wrote it.
sign_one() {
    local file="$1" identifier="$2" identity="$3"
    local copy="$file.signing" pid watchdog status
    command cp -pf "$file" "$copy" || return 1
    codesign --force --sign "$identity" --identifier "$identifier" \
        --timestamp=none "$copy" >/dev/null 2>"$copy.log" </dev/null &
    pid=$!
    (sleep "$sign_timeout_seconds" && kill "$pid") >/dev/null 2>&1 </dev/null &
    watchdog=$!
    wait "$pid"
    status=$?
    kill "$watchdog" >/dev/null 2>&1
    wait "$watchdog" >/dev/null 2>&1
    if [[ $status -eq 0 ]] && codesign --verify "$copy" >/dev/null 2>>"$copy.log" &&
        mv -f "$copy" "$file"; then
        command rm -f "$copy.log"
        return 0
    fi
    sed 's/^/  codesign: /' "$copy.log" >&2
    command rm -f "$copy" "$copy.log"
    return 1
}

identity="$(choose_identity)"
if [[ "$identity" == - ]]; then exit 0; fi
if [[ -z "$identity" ]]; then
    echo 'sign-dev-macos: no "Apple Development" signing identity, so the build keeps its ad hoc signature and macOS privacy grants will not survive a rebuild; set PHUX_DEV_CODESIGN_IDENTITY to a name that security find-identity -v -p codesigning lists.' >&2
    exit 0
fi

for file in "$@"; do
    if [[ ! -f "$file" ]]; then
        echo "sign-dev-macos: $file is not a file; skipped" >&2
        continue
    fi
    if ! identifier="$(identifier_for "$file")"; then
        echo "sign-dev-macos: $file is not phux or phux-mcp; left as it is" >&2
        continue
    fi
    if ! sign_one "$file" "$identifier" "$identity"; then
        echo "sign-dev-macos: could not sign $file as $identifier; it keeps its ad hoc signature and macOS privacy grants will not survive this rebuild" >&2
    fi
done
exit 0
