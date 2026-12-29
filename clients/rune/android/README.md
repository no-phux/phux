# The phux app on Android

`PhoneActivity` lists computers and handles pairing. Run `phux pair --enroll`
on the computer, open or paste the link, then compare the confirmation code
before approving. Tap a computer to connect. Back returns to the list.

The bundled [Blood client](../../../blood/web) runs in Android System WebView.
For paired sessions, a message port carries only frames and connection events.
Rust authenticates the selected computer using the same trust checks as iOS,
then carries the frames over `Way`. The page receives no keys, tokens or dial
addresses. Use a phux 2.0 server and a current Android System WebView. The
terminal has the web client's keyboard and touch controls. The older native
workspace, attachment picker and 1.x client are unavailable.

For LAN connections, check [Android permissions](../MOBILE_GAPS.md#android).

Share a `https://link.phux.computer/` link to phux from Android's share sheet
to view a session or join a chat. `ShareActivity` opens the bundled Blood
client in Android System WebView. It asks before connecting over WSS. Back
closes the session. This page has a separate origin and no native message port.

## Upgrading

Install over the existing app with the same application ID and signing key.
`Computers.java` reads `files/handset/computers.json` version 1 and opens the
old encrypted entries using the original Android Keystore alias, service and
account. The first successful save writes all records together in an encrypted
file under `noBackupFilesDir`. It leaves the old records untouched. Downgrading
does not expose later changes to the older app.

If any old record fails authentication the import stops, and no records are
overwritten. Unlock the phone and retry. Clearing app data, uninstalling or
losing the original Keystore key requires fresh pairing. The app opens at the
computer list and does not restore the old last-opened session.

## Build

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo xtask android build --release --out build/android-kit   # from clients/rune
```

The build registers both activities and bundles the client in `assets/phone`.
It needs the web build's LLVM toolchain (including `wasm-ld`). The pinned
Blood compiler targets Android arm64 starting at API 28 and has no Android
static library target. WebAssembly keeps the kit's API 26 minimum and both ABIs.

The NDK comes from `ANDROID_NDK_HOME`, `ANDROID_NDK_ROOT`, or the newest one
under `$ANDROID_HOME/ndk` (`~/Library/Android/sdk/ndk` on macOS). The kit:

| Path | What |
| --- | --- |
| `jniLibs/<abi>/libphux_rune_android.so` | Pairing and transport (`arm64-v8a`, `x86_64`) |
| `java/dev/phux/phone/` | Native host, credential store and session bridge |
| `AndroidManifest.xml` | This directory's manifest: activity, links, permissions |
| `proguard-rules.pro` | Keep the JNI entry points |
| `assets/` | `LICENSE`, `NOTICE` and shipped crates' `THIRD-PARTY-NOTICES.txt` |
| `kit.json` | ABIs, profile and minimum SDK |

The kit carries no identity, version or signing. phux-mobile's Gradle build
(`android/app` there) adds the Play identity, launcher icon and upload key,
and builds the APK and App Bundle.

## Run

```sh
adb install -r app-debug.apk
adb shell am start -n dev.phux.mobile/dev.phux.phone.PhoneActivity
```

For an upgrade test, pair before installing, reopen the saved computer after
installing, pair a second one, restart and verify both. Confirm that a shared
link still asks for consent and Back closes only the shared session.
