# The phux app on Android

`PhoneActivity` lists computers and handles pairing. Run `phux pair --enroll`
on the computer, open or paste the link, then compare the confirmation code
before approving. Tap a computer to connect. Back returns to the list.

Android gives the app its first link again when it restarts it, for example
after an update. `UsedLinks` keeps digests of the links that were paired by,
so such a link opens the list instead.

On arm64 Android 9 (API 28) or newer with Vulkan 1.1, a computer opens in the
[shared phone workspace](../../../blood/phone) on BloodView, as on the iPhone.
The session drawer, pane headers, terminal and key row come from the desktop
and iPhone code. The Activity unlocks just the selected computer. Back closes
what is open one level at a time, then shows Sessions, then returns to
Computers. Uncheck **Native Blood workspace** there to use the web terminal
instead; the choice is kept across launches. Older devices, x86_64 and shared
links use WebView.

Elsewhere, and with the option off, the [Blood client](../../../blood/web) runs in Android System WebView.
For paired sessions, a message port carries only frames and connection events.
Rust authenticates the selected computer using the same trust checks as iOS,
then carries the frames over `Way`. The page receives no keys, tokens or dial
addresses. Use a phux 2.0 server and a current Android System WebView. The
terminal has the web client's keyboard and touch controls. Links open in the
phone's browser. The older native
Rune interface, attachment picker and 1.x client are unavailable.

On Android 17 the app asks for access to nearby devices before it first dials
a computer on the local network. After a refusal it links to its settings.

Share a `https://link.phux.computer/` link to phux from Android's share sheet
to view a session or join a chat. `ShareActivity` opens the bundled Blood
client in Android System WebView. It asks before connecting over WSS. Back
closes the session. This page has a separate origin and no native message port.

## Upgrading

Install over the existing app with the same application ID and signing key.
The app lists `files/handset/computers.json` version 1 without opening any
old secrets. Selecting a computer reads its pairing and key using the original
Android Keystore alias, service and account. If that fails, unlock the phone
and tap **Try again**, or pair the same endpoint again. Other computers remain
usable. A fresh pairing replaces the old one only after enrollment succeeds.

**Forget** asks for confirmation and removes the pairing from this phone.
It does not revoke the credential on the server. Forget and replacement first
commit an encrypted list under `noBackupFilesDir`, including references to
untouched legacy entries. They then remove the old pairing secret, the device
key when no remaining computer uses it, and the public record. If cleanup
fails, returning to the list retries it. **Retry cleanup** remains available
until it succeeds. Even an empty encrypted list takes precedence over the old
index. If the encrypted list cannot be opened, the app refuses changes.

The app opens at the computer list. The preview saves layout and pane selection
under `noBackupFilesDir/workspace/<device key id>` separately from credentials.
It opens the session list after unlocking. A fresh key starts a new workspace;
forgetting a pairing does not erase old layout files.
Clearing app data or uninstalling requires fresh pairing.

Run `bash clients/rune/android/tests/computers.sh` with Java 17,
`ANDROID_HOME` or `ANDROID_JAR` (compile SDK 35+), Bun and Clang.
On macOS and Linux it checks swipe and hold recognition against a recording phone ABI.
It compiles the host and exercises real
encrypted files with in-memory substitutes for Keystore and preferences.
`tests/looper` stands in for Android's Looper, whose epoll set keeps a
descriptor that is closed too early.
`tests/typing` has a BloodView that keeps what the editor tells it, to check
that a composed word goes to the shell once and leaves the cursor, and that
several lines from the keyboard's clipboard go as a paste.
The same BloodView hears of a new theme or text size of the phone.
It hears of a finger that rests.
Its WebView counts keys, to check that the page gets each Escape that ends no composed word.
The script downloads a checksum-pinned Android JSON jar for the JVM test
only. Set `ANDROID_JSON_JAR` to a local copy for offline use. Where there is none
yet, the jar is put there.
With the directory of a kit as its argument, the script compiles and tests the Java in that kit, as CI does. That
fails when the kit misses a class.

## Build

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo xtask android build --release --out build/android-kit   # from clients/rune
```

The build registers both activities and bundles the client in `assets/phone`.
It needs the web build's LLVM toolchain (including `wasm-ld`). The pinned
Blood compiler builds `phone` as an Android arm64 `cdylib` with the Vulkan
renderer and JNI bridge in `native/`. The preview loads only on compatible
devices. WebAssembly keeps the kit's API 26 minimum and both ABIs.

The NDK comes from `ANDROID_NDK_HOME`, `ANDROID_NDK_ROOT`, or the newest one
under `$ANDROID_HOME/ndk` (`~/Library/Android/sdk/ndk` on macOS). The kit:

| Path | What |
| --- | --- |
| `jniLibs/<abi>/libphux_rune_android.so` | Pairing and transport (`arm64-v8a`, `x86_64`) |
| `jniLibs/arm64-v8a/libphux_workspace.so` | Phone workspace, Android API 28+ |
| `java/org/bloodlang/ui/` | BloodView and platform helpers from the same compiler pin |
| `java/dev/phux/phone/` | Native host, credential store and session bridge |
| `AndroidManifest.xml` | This directory's manifest: activity, links, permissions |
| `proguard-rules.pro` | Keep the JNI entry points |
| `assets/` | `LICENSE`, `NOTICE` and shipped crates' `THIRD-PARTY-NOTICES.txt` |
| `kit.json` | ABIs, profile and minimum SDK |

The kit carries no identity, version or signing. phux-mobile's Gradle build
(`android/app` there) adds the Play identity, launcher icon and upload key,
and builds the APK and App Bundle. Its main source set must include
`java.directories.add(kit.resolve("java").path)` so Gradle compiles the
Activity classes. Verify `:app:compileDebugJavaWithJavac` has sources.

## Run

```sh
adb install -r app-debug.apk
adb shell am start -n dev.phux.mobile/dev.phux.phone.PhoneActivity
```

For an upgrade test, pair before installing, reopen the saved computer after
installing, pair a second one, restart and verify both. Confirm that a shared
link still asks for consent and Back closes only the shared session.

For the native preview, use an arm64 emulator with Vulkan enabled. Enable
the option, open the saved computer and select a session. Tap the pane and
type `echo ANDROID_BLOOD_OK` with the keyboard. Check the output from the
computer with `phux snapshot SESSION`. With two panes in the session, run
`adb shell wm size 2304x1800` on a test AVD, check both panes, then
`adb shell wm size reset` and check the focused pane. Reopen the wide size
to verify both panes return. Reset the size afterwards. Check reconnect by
restarting the isolated test server, then test Back, and the WebView path
with the option unchecked (it stays unchecked after the app restarts). For an
emulator dialing loopback as `10.0.2.2`, start the test server with `PHUX_WS_SECURE=1` so QUIC expects the phone's bearer.

With two folded panes, swipe across the terminal in each direction to
switch panes. Swipe right from within 64 dp of the left edge (outside the
system Back gesture area) to open Sessions. Swipe left to return. Open
More and swipe right to back out. Check that vertical scrolling, short
swipes and swipes reversed before release leave the pane unchanged.

Rest a finger on a word. It is selected, with two ends and the Copy menu,
and more with it when the finger goes on. The keyboard stays as it was.

Dismiss the keyboard with Back, press Home, then reopen the app. Check
that the pane redraws, the keyboard stays hidden and a tap brings it back.
Repeat on Sessions. `adb shell dumpsys SurfaceFlinger --list` should show
the `PhoneActivity` SurfaceView vanish and return with a new layer ID.
`PhoneActivity` sets `FLAG_SECURE` to protect pairing and terminal content,
so Android screenshots (including `adb shell screencap`) show a black
rectangle even when the workspace is visible. Verify on the emulator
display using an isolated test session. Keep the secure flag enabled.

Native workspace limitations: one unlocked computer at a time, text-only
clipboard, no Android accessibility tree for the workspace yet, and no native
workspace on devices without Vulkan 1.1.
