#!/usr/bin/env bash
# hears.sh APP: whether the signatures of the app and of its phux-voice let them use the microphone. Without that a Mac
# gives phux-voice silence and never asks the person.
set -euo pipefail
for signed in "$1" "$1/Contents/MacOS/phux-voice"; do
  codesign -d --entitlements - --xml "$signed" 2>/dev/null | tr -d '[:space:]' |
    grep -F '<key>com.apple.security.device.audio-input</key><true/>' >/dev/null ||
    { echo "hears.sh: $signed is signed without the microphone" >&2; exit 1; }
done
