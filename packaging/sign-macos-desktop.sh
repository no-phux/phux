#!/usr/bin/env bash
# Stable macOS distribution of the Phux app: Developer ID sign, notarize and
# staple the app into OUTPUT.zip (the updater's archive) and, when named,
# OUTPUT.dmg (the drag-to-Applications download). Signs only with the
# temporary identity.
set -euo pipefail

for name in APPLE_DEVELOPER_ID_P12 APPLE_DEVELOPER_ID_PASSWORD APPLE_NOTARY_KEY_P8 APPLE_NOTARY_KEY_ID APPLE_NOTARY_ISSUER_ID; do
    if [[ -z "${!name:-}" ]]; then
        echo "Missing $name; see docs/releasing.md#macos-desktop-signing. A macOS release requires Developer ID and notarization." >&2
        exit 1
    fi
done
[[ "$APPLE_NOTARY_KEY_ID" =~ ^[A-Z0-9]{10}$ ]] || { echo 'Invalid Apple notary key ID' >&2; exit 1; }
[[ "$APPLE_NOTARY_ISSUER_ID" =~ ^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$ ]] || { echo 'Invalid Apple notary issuer ID' >&2; exit 1; }
if [[ "${1:-}" == --check-config ]]; then exit 0; fi
# --zip-only is the only app output there is; the flag stays accepted.
if [[ "${1:-}" == --zip-only ]]; then shift; fi
# --binaries: sign and notarize bare Mach-O executables in place (the CLI
# archives), so the firewall's signed-software allowance covers them
# (phux-9lj9). A bare executable cannot hold a stapled ticket; Gatekeeper
# looks it up online.
binaries=()
if [[ "${1:-}" == --binaries ]]; then
    shift
    [[ $# -gt 0 ]] || { echo 'Usage: sign-macos-desktop.sh --binaries FILE...' >&2; exit 2; }
    for file in "$@"; do test -x "$file"; done
    binaries=("$@")
elif [[ ($# != 2 && $# != 3) || "$2" != *.zip || ($# == 3 && "$3" != *.dmg) ]]; then
    echo 'Usage: sign-macos-desktop.sh [--zip-only] APP OUTPUT.zip [OUTPUT.dmg] | --binaries FILE...' >&2
    exit 2
else
    app="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
    mkdir -p "$(dirname "$2")"
    archive="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"
    test -f "$app/Contents/Info.plist"
    test ! -e "$archive"
    dmg=""
    if [[ $# == 3 ]]; then
        mkdir -p "$(dirname "$3")"
        dmg="$(cd "$(dirname "$3")" && pwd)/$(basename "$3")"
        test ! -e "$dmg"
    fi
fi
work="$(mktemp -d "${TMPDIR:-/tmp}/phux-apple-sign.XXXXXX")"
keychain="$work/release.keychain-db"
original_keychains=()
search_list_changed=0
cleanup() {
    if [[ "$search_list_changed" -eq 1 ]]; then
        security list-keychains -d user -s ${original_keychains[@]+"${original_keychains[@]}"} >/dev/null 2>&1 ||
            echo 'Warning: could not restore the original keychain search list' >&2
    fi
    security delete-keychain "$keychain" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT
umask 077
printf '%s' "$APPLE_DEVELOPER_ID_P12" | base64 --decode > "$work/identity.p12"
printf '%s' "$APPLE_NOTARY_KEY_P8" | base64 --decode > "$work/notary.p8"
password="$(uuidgen)"
security list-keychains -d user > "$work/original-keychains"
while IFS= read -r entry; do
    entry="$(printf '%s\n' "$entry" | sed 's/^[[:space:]]*"//; s/"[[:space:]]*$//')"
    [[ -n "$entry" ]] || continue
    original_keychains+=("$entry")
done < "$work/original-keychains"
security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$work/identity.p12" -k "$keychain" -P "$APPLE_DEVELOPER_ID_PASSWORD" -T /usr/bin/codesign >/dev/null
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null
# --keychain restricts identity lookup, but codesign still resolves the
# certificate chain through the user search list (codesign(1)). macOS 26
# cannot use the imported identity reliably unless this keychain is listed.
# Keep existing chain certificates available; --keychain still prevents any
# login identity from being selected. Restore the exact prior list on exit.
search_list_changed=1
security list-keychains -d user -s "$keychain" ${original_keychains[@]+"${original_keychains[@]}"}
identities="$(security find-identity -v -p codesigning "$keychain" | awk '/"Developer ID Application:/ {print $2}')"
if [[ -z "$identities" || "$identities" == *$'\n'* ]]; then
    echo 'The P12 must contain exactly one valid Developer ID Application identity (not Apple Distribution).' >&2
    exit 1
fi

notarize() {
    local file="$1" receipt="$2"
    if ! xcrun notarytool submit "$file" --key "$work/notary.p8" \
        --key-id "$APPLE_NOTARY_KEY_ID" --issuer "$APPLE_NOTARY_ISSUER_ID" \
        --wait --timeout 30m --output-format json > "$receipt"; then
        cat "$receipt" >&2
        echo 'Apple notarization failed or timed out; no artifacts may publish.' >&2
        return 1
    fi
    if ! jq -e '.status == "Accepted"' "$receipt" >/dev/null; then
        cat "$receipt" >&2
        echo 'Apple did not accept the notarization; no artifacts may publish.' >&2
        return 1
    fi
}

# Apple's timestamp service is away for a moment now and then. Only that is tried
# again; any other failure is final.
sign() {
    local wait log="$work/codesign.log"
    for wait in 10 30 60 120 0; do
        if codesign --keychain "$keychain" --sign "$identities" --timestamp "$@" 2> "$log"; then
            cat "$log" >&2
            return 0
        fi
        cat "$log" >&2
        grep -qi 'timestamp' "$log" || return 1
        [[ "$wait" -gt 0 ]] || return 1
        echo "Apple gave no timestamp; trying again in ${wait}s" >&2
        sleep "$wait"
    done
}

if [[ ${#binaries[@]} -gt 0 ]]; then
    for file in "${binaries[@]}"; do
        # The edge is started from a folder that its build names. macOS knows it by this in each.
        if [[ "$(basename "$file")" == phux-edge ]]; then
            sign --force --options runtime --identifier sh.phux.edge "$file"
        else
            sign --force --options runtime "$file"
        fi
        codesign --verify --strict --verbose=2 "$file"
    done
    bash "$(dirname "${BASH_SOURCE[0]}")/keeps-permissions.sh" "${binaries[@]}"
    zip -qj "$work/submission.zip" "${binaries[@]}"
    notarize "$work/submission.zip" "$work/binaries-notary.json"
    exit 0
fi

# Sign bundled executables before sealing the app; never mutate them after signing.
for helper in phux tmd; do
    if [[ -e "$app/Contents/MacOS/$helper" ]]; then
        test -x "$app/Contents/MacOS/$helper"
        sign --force --options runtime "$app/Contents/MacOS/$helper"
    fi
done
seal=()
if [[ -e "$app/Contents/MacOS/phux-voice" ]]; then
    # It hears the microphone, for which the system asks in the name of the app.
    blood="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/blood-desktop"
    seal=(--entitlements "$blood/voice.entitlements")
    sign --force --options runtime "${seal[@]}" "$app/Contents/MacOS/phux-voice"
fi
sign --force --options runtime ${seal[@]+"${seal[@]}"} "$app"
codesign --verify --deep --strict --verbose=2 "$app"
bash "$(dirname "${BASH_SOURCE[0]}")/keeps-permissions.sh" "$app"
# Before Apple gets it: a notarized app that cannot hear would be found only by people.
[[ ${#seal[@]} -eq 0 ]] || bash "$blood/hears.sh" "$app"

# Staple the app BEFORE making the final container so ZIP updaters receive
# the ticket too (including on an offline first launch).
ditto -c -k --norsrc --keepParent "$app" "$work/submission.zip"
notarize "$work/submission.zip" "${archive%.zip}-app-notary.json"
xcrun stapler staple "$app"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose=2 "$app"
ditto -c -k --norsrc --keepParent "$app" "$archive"
[[ -n "$dmg" ]] || exit 0

# The download: the stapled app beside an Applications link, in a signed,
# notarized and stapled read-only image.
# The image names the app by its bundle name, not by the directory it was
# signed in: the updater's zip keeps the app's former directory name,
# and a download should not.
name="$(plutil -extract CFBundleName raw "$app/Contents/Info.plist")"
[[ -n "$name" && "$name" != */* && "$name" != .* ]]
mkdir "$work/stage"
ditto "$app" "$work/stage/$name.app"
ln -s /Applications "$work/stage/Applications"
hdiutil create -volname "$name" -srcfolder "$work/stage" \
    -fs HFS+ -format UDZO -ov "$work/download.dmg"
hdiutil verify "$work/download.dmg"
sign "$work/download.dmg"
notarize "$work/download.dmg" "${archive%.zip}-dmg-notary.json"
xcrun stapler staple "$work/download.dmg"
xcrun stapler validate "$work/download.dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$work/download.dmg"
mv "$work/download.dmg" "$dmg"
