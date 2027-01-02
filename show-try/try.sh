set -uo pipefail
out="$RUNNER_TEMP/show"; mkdir -p "$out/Try.app"; here="$(cd "$(dirname "$0")" && pwd)"; src="$here/../clients/rune/ios/Sources"
xcodebuild -version | tee "$out/xcode.txt"; ls -d /Applications/Xcode*.app >>"$out/xcode.txt"; xcrun --sdk iphoneos --show-sdk-version >>"$out/xcode.txt"
sdk="$(xcrun --sdk iphonesimulator --show-sdk-path)"
xcrun --sdk iphonesimulator swiftc -swift-version 6 -strict-concurrency=complete -warnings-as-errors -target arm64-apple-ios26.0-simulator -sdk "$sdk" -wmo -Onone -parse-as-library -module-name Try \
  "$here/Try.swift" "$src"/ShowAgent*.swift -o "$out/Try.app/Try" 2>&1 | tee "$out/swift.log"
[ -x "$out/Try.app/Try" ] || exit 1
cat >"$out/Try.app/Info.plist" <<'P'
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>sh.phux.try</string><key>CFBundleExecutable</key><string>Try</string><key>CFBundleName</key><string>Try</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>1</string><key>CFBundleVersion</key><string>1</string>
<key>MinimumOSVersion</key><string>26.0</string><key>LSRequiresIPhoneOS</key><true/><key>UILaunchScreen</key><dict/><key>NSMicrophoneUsageDescription</key><string>x</string><key>NSSpeechRecognitionUsageDescription</key><string>x</string>
<key>UIApplicationSceneManifest</key><dict><key>UIApplicationSupportsMultipleScenes</key><false/></dict></dict></plist>
P
codesign --force --sign - "$out/Try.app"
xcrun simctl list devicetypes runtimes >"$out/devices.txt"
runtime="$(xcrun simctl list runtimes -j | jq -r '[.runtimes[]|select(.isAvailable and .platform=="iOS")]|last|.identifier')"
try() { # NAME TYPE ARGS
  local name="$1" type="$2"; shift 2; local u d
  local r; r="$(xcrun simctl list runtimes -j | jq -r --arg t "$type" '[.runtimes[]|select(.isAvailable and .platform=="iOS" and any(.supportedDeviceTypes[]; .identifier==$t))]|last|.identifier')"; echo "$name: $type on $r"
  u="$(xcrun simctl create "show-$name" "$type" "$r")" || { echo "no $name"; return 0; }
  xcrun simctl bootstatus "$u" -b >/dev/null; xcrun simctl install "$u" "$out/Try.app"
  xcrun simctl privacy "$u" grant microphone sh.phux.try
  xcrun simctl launch "$u" sh.phux.try "$@"; d="$(xcrun simctl get_app_container "$u" sh.phux.try data)/Documents"
  mkdir -p "$out/$name"
  for _ in $(seq 600); do
    if [ -f "$d/step.txt" ]; then s="$(cat "$d/step.txt")"; [ "$s" = 5-discarded ] && sleep 0.6 || sleep 1.5; xcrun simctl io "$u" screenshot "$out/$name/$s.png" 2>>"$out/$name/shots.log" || for x in internal external; do xcrun simctl io "$u" screenshot --display=$x "$out/$name/$s-$x.png" 2>>"$out/$name/shots.log"; done; rm -f "$d/step.txt"; fi
    [ -f "$d/done.txt" ] && break; sleep 0.2
  done
  cp "$d"/* "$out/$name/"; cat "$out/$name/log.txt"; cp ~/Library/Logs/DiagnosticReports/Try* "$out/$name/" 2>/dev/null
  xcrun simctl shutdown "$u"; xcrun simctl delete "$u"
}
pick() { xcrun simctl list devicetypes -j | jq -r --arg n "$1" '[.devicetypes[]|select(.name|test($n))]|last|.identifier // empty'; }
try phone "$(pick '^iPhone 1[67] Pro$')" --framebuffer-only
try duo "$(pick Duo)"
