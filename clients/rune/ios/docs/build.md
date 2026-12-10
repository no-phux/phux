# Build and qualify

Back to [Native Rune on iOS](../README.md).

Requires Xcode with iOS simulator SDK, Rust's `aarch64-apple-ios-sim` and
`aarch64-apple-ios` targets, plus the repository's normal build dependencies.
Minimum iOS is 26.0. Build the server at the repository root, then run the
`cargo xtask ios` drivers from `clients/rune` with absolute evidence paths
outside the worktree:

```sh
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE cargo build --locked -p phux
phux="$PWD/target/debug/phux"
cd clients/rune
cargo xtask ios build --target simulator --out /absolute/scratch/ios-sim
cargo xtask ios build --target device --out /absolute/scratch/ios-device
cargo xtask ios qualify --app '/absolute/scratch/ios-sim/Phux Rune.app' \
  --phux "$phux" --out /absolute/scratch/ios-proof
cargo xtask ios qualify --app '/absolute/scratch/ios-sim/Phux Rune.app' \
  --phux "$phux" --transport wss --out /absolute/scratch/ios-wss-proof
```

The direct Swift/static-library build needs no generated Xcode project or
new project generator. A small Swift package supplies the Tailscale directory
and SSH client; its pinned dynamic TailscaleKit framework is embedded and
signed inside-out. Builds resolve these dependencies into the output path,
not the checkout. The build derives Rust's ordered native link flags, bundles
Cargo, Swift and Go license notices, and ad-hoc signs the simulator app.
It compiles a small asset catalog with `actool`: a launch colour matching
the terminal ground, and `ios/AppIcon.png`, which is
`packaging/AppIcon.png` flattened onto its own ground (an iOS icon may not
have transparent corners). Use `--release` for a build meant for a phone:
a debug build of the renderer is not representative of how it scrolls. The device bundle
is linked **without provisioning or distribution signing**, not installable
device qualification. Do not install it over another app or use production
Phux to run a test.

Another app identity: [Distribution](../DISTRIBUTION.md).

## Direct installation without TestFlight

`ios build --target device` still produces an unsigned bundle. To make an
installable preview, obtain an **ad-hoc distribution** profile for the exact
`sh.phux.rune.ios` App ID, the existing Apple Distribution certificate and
each intended phone's registered UDID. An old phone's profile does not
authorize a newer phone merely because Xcode knows its name.

```sh
cargo xtask ios package-ota \
  --app '/absolute/scratch/ios-device/Phux Rune.app' \
  --profile /absolute/private/Rune.mobileprovision \
  --identity APPLE_DISTRIBUTION_CERTIFICATE_SHA1 \
  --keychain /absolute/private/login.keychain-db \
  --device-udid REGISTERED_PHONE_UDID \
  --base-url https://private.example/rune-preview/ \
  --out /absolute/scratch/rune-ota
```

Host **only the generated `site/` directory** at that HTTPS URL. It contains
the IPA, manifest and Safari installation page; the rest of the output is
not web content. Private Tailscale HTTPS hosting is one option; verify the
page, manifest and complete IPA download before sharing the link. The phone
must be able to reach it. Serve `.plist` as `text/xml` and `.ipa` as
`application/octet-stream`. Do not expose server credentials or pairing tickets
in the page, manifest or IPA.

Packaging rejects expired/development/store/enterprise profiles, missing
device coverage, wrong bundle/certificate, simulator binaries and unsupported
nested executables/symlinks. Only the expected device TailscaleKit framework
is admitted; it is signed without app entitlements before the app. Packaging
signs using the local keychain without exporting
the private key, verifies the signature and exact authorized entitlements,
and never installs an app, changes provisioning or uploads to TestFlight.
The user must approve installation on the phone. A signed IPA and reachable
install page are **not** proof that the app installed, launched or passed
physical-device qualification.

`--keychain` is optional. It scopes profile decoding and both the framework
and app signatures to that existing keychain, without changing shared defaults,
trust or key access. This matters when the signing process's default is the
system keychain even though the user's login keychain is unlocked. Query and
unlock the selected keychain, not an unrelated default.

## Scheduled phone updates

`just phone` puts the newest green main on the registered iPhone using
signed ad-hoc distribution and its existing paired-device connection, not
TestFlight; `just phone install-watch` does it every time main moves.
[DELIVERY.md](../DELIVERY.md) defines the private configuration, early
installed-version check, source-derived build number, immutable OTA
fallback, in-place install and independent verification. No uninstall,
credential reset, app launch or silent-OTA claim is part of delivery.
