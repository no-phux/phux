# The phux app on Android

Rune's `RuneActivity` loads the Rust library built here. Android supplies
input, accessibility, credentials and file pickers. Rust handles pairing
and draws the [phone interface](../MOBILE.md) shared with iOS.

For LAN connections, check [Android permissions](../MOBILE_GAPS.md#android).

Share a `https://link.phux.computer/` link to phux from Android's share sheet
to view a session or join a chat. `ShareActivity` opens the bundled Blood
client in Android System WebView. It asks before connecting over WSS. Back
closes the session. Paired computers and their keys stay in the Rune host.

## Build

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo xtask android build --release --out build/android-kit   # from clients/rune
```

The build adds `java/dev/phux/phone/ShareActivity.java`, registers
the activity and bundles the [web client](../../../blood/web) in `assets/phone`.
It needs the web build's LLVM toolchain (including `wasm-ld`). The pinned
Blood compiler targets Android arm64 starting at API 28 and has no Android
static library target. WebAssembly keeps the kit's API 26 minimum and both ABIs.

The NDK comes from `ANDROID_NDK_HOME`, `ANDROID_NDK_ROOT`, or the newest one
under `$ANDROID_HOME/ndk` (`~/Library/Android/sdk/ndk` on macOS). The kit:

| Path | What |
| --- | --- |
| `jniLibs/<abi>/libphux_rune_android.so` | The app, per ABI (`arm64-v8a`, `x86_64`) |
| `java/dev/rune/` | Rune's Android host, from the locked Rune checkout |
| `AndroidManifest.xml` | This directory's manifest: activity, links, permissions |
| `proguard-rules.pro` | Rune's keep rules for what JNI reaches |
| `assets/` | `LICENSE`, `NOTICE` and shipped crates' `THIRD-PARTY-NOTICES.txt` |
| `kit.json` | ABIs, profile and minimum SDK |

The kit carries no identity, version or signing. phux-mobile's Gradle build
(`android/app` there) adds the Play identity, launcher icon and upload key,
and builds the APK and App Bundle.

## Run

```sh
adb install -r app-debug.apk
adb shell am start -n dev.phux.mobile/dev.rune.RuneActivity
adb shell am start -a android.intent.action.VIEW -d 'phux://connect?...'   # pair
adb logcat -s Rune
```

A debuggable build takes Rune's inspector:
`--es dev.rune.INSPECT_SOCKET localabstract:rune-inspect`, then
`adb forward tcp:9222 localabstract:rune-inspect` and `rune inspect`.
