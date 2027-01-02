#!/usr/bin/env bash
# Run from any directory with Java 17 and an Android SDK. Only the host test
# uses the standalone Android JSON implementation; the app uses the platform.
# With the directory of a kit, it tests the Java that the kit holds.
set -euo pipefail
kit=${1:+$(cd "$1" && pwd)}
cd "$(dirname "$0")/.."
sdk=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/.local/share/phux-mobile/android-sdk}}
platforms=("$sdk"/platforms/android-*/android.jar)
api=${ANDROID_JAR:-${platforms[${#platforms[@]}-1]}}
[[ -f "$api" ]] || { echo "Set ANDROID_JAR to an SDK platform android.jar" >&2; exit 1; }
tmp=$(mktemp -d "${TMPDIR:-/tmp}/phux-computers.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
json=${ANDROID_JSON_JAR:-$tmp/json.jar}
if [[ ! -f "$json" ]]; then
    # Maven Central sometimes answers 429: curl waits and asks again.
    curl -fsSL --retry 5 --retry-all-errors --max-time 30 -o "$json" \
        https://repo.maven.apache.org/maven2/com/vaadin/external/google/android-json/0.0.20131108.vaadin1/android-json-0.0.20131108.vaadin1.jar
fi
echo "dfb7bae2f404cfe0b72b4d23944698cb716b7665171812a0a4d0f5926c0fac79  $json" | shasum -a 256 -c -
# Use the same pinned View classes the Android kit packages.
ui=$(bun -e 'import { androidUi, exclusively, workspace } from "../../../tools/src/blood/desk.ts";
  exclusively(workspace); console.log(androidUi())' | tail -1)
sources=(./*.java native/*.java "$ui"/java/org/bloodlang/ui/*.java)
[[ -z "$kit" ]] || sources=("$kit"/java/dev/phux/phone/*.java "$kit"/java/org/bloodlang/ui/*.java)
javac --release 17 -cp "$api" -d "$tmp" "${sources[@]}" tests/ComputersTest.java
java -ea -cp "$tmp:$json:$api" dev.phux.phone.ComputersTest "$tmp"
# The same Workspace on a Looper of the test's own.
javac --release 17 -d "$tmp/looper" tests/looper/*.java
java -ea -cp "$tmp/looper:$tmp:$api" dev.phux.phone.WatchTest
# The editor of the same Workspace, with a BloodView that keeps what it is told.
javac --release 17 -cp "$tmp:$api" -d "$tmp/typing" tests/typing/*.java
java -ea -cp "$tmp/typing:$tmp:$api" dev.phux.phone.TypingTest
java -ea -cp "$tmp/typing:$tmp:$api" dev.phux.phone.IconsTest
java -ea -cp "$tmp/typing:$tmp:$api" dev.phux.phone.PageTest
java -ea -cp "$tmp/typing:$tmp:$api" dev.phux.phone.HoldTest

# Link only the recognizer, without the Android renderer or a running JVM.
jdk=${JAVA_HOME:-$(javac -J-XshowSettings:properties -version 2>&1 | sed -n 's/^ *java.home = //p')}
case "$(uname)" in
    Darwin)
        # The Nix linker wrapper can recursively invoke itself via xcrun.
        source ../../../dev/lib/apple-toolchain-env.sh
        platform=darwin
        strip=-Wl,-dead_strip
        lib=dylib
        ;;
    Linux) platform=linux; lib=so; strip=-Wl,--gc-sections ;;
    *) exit 0 ;;
esac
"${BLOOD_CC:-clang}" -std=gnu2x -O2 -ffunction-sections "$strip" \
    -I"$jdk/include" -I"$jdk/include/$platform" -I"$ui/.." tests/gestures.c -lm -o "$tmp/gestures"
"$tmp/gestures"
echo "Android swipe and hold recognition passed"

# The Activity itself, which loads the transport. An empty library stands in for that.
"${BLOOD_CC:-clang}" -shared -x c /dev/null -o "$tmp/libphux_rune_android.$lib"
java -ea -Djava.library.path="$tmp" -cp "$tmp/typing:$tmp:$api" dev.phux.phone.BackTest
java -ea -Djava.library.path="$tmp" -cp "$tmp/typing:$tmp:$api" dev.phux.phone.LookTest
