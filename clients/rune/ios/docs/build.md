# Build and qualify

Back to [The phux app on iOS](../README.md).

Requires Xcode with the iOS simulator SDK, the Rust targets
`aarch64-apple-ios-sim` and `aarch64-apple-ios`, and the repository's normal build
dependencies; minimum iOS is 26.0. Build the server at the repository root, then
run the `cargo xtask ios` drivers from `clients/rune` with absolute evidence paths
outside the worktree:

```sh
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE cargo build --locked -p phux
phux="$PWD/target/debug/phux"
cd clients/rune
cargo xtask ios build --features phux-rune/line2 --target simulator --out /absolute/scratch/ios-sim
cargo xtask ios build --features phux-rune/line2 --target device --out /absolute/scratch/ios-device
cargo xtask ios qualify --server 2 --app '/absolute/scratch/ios-sim/Phux Rune.app' \
  --phux "$phux" --out /absolute/scratch/ios-proof
cargo xtask ios qualify --server 2 --app '/absolute/scratch/ios-sim/Phux Rune.app' \
  --phux "$phux" --transport wss --out /absolute/scratch/ios-wss-proof
```

`--server 2` starts phux's 2.0 server. The simulator first pairs, sends a
shell challenge through the native keyboard and waits for Blood to show the
answer. It saves `blood-terminal.json` and `blood-terminal.png` before the
full workspace checks. Use `--server 1` with a 1.x binary for compatibility.

## How the build works

A direct Swift and static-library build with no generated Xcode project. A small
Swift package supplies the Tailscale directory and SSH client, and its pinned
dynamic TailscaleKit framework is embedded and signed inside-out. Dependencies
resolve under the output path instead of the checkout, and the build derives
Rust's ordered native link flags, bundles Cargo, Swift and Go licence notices and
ad-hoc signs the simulator app. `actool` compiles a launch colour matching the
terminal ground and `ios/AppIcon.png`, which iOS will not accept with transparent
corners.

Use `--release` for a phone build, since a debug renderer does not represent
scrolling. The device bundle is linked **without provisioning or distribution
signing**, so it is neither installable nor device qualification: never install it
over another app or point it at production Phux.

Another app identity: [Distribution](../DISTRIBUTION.md).

## Direct installation without TestFlight

`ios build --target device` produces an unsigned bundle. To install it, obtain an
**ad-hoc distribution** profile for the exact `sh.phux.rune.ios` App ID, the
existing Apple Distribution certificate and every intended phone's registered
UDID; an old phone's profile does not authorize a newer phone.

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

Host **only the generated `site/` directory** at that HTTPS URL; the rest of the
output is not web content, and private Tailscale HTTPS hosting is one option. Serve
`.plist` as `text/xml` and `.ipa` as `application/octet-stream`, verify the page,
manifest and complete IPA download before sharing the link, and never expose server
credentials or pairing tickets in the page, manifest or IPA.

Packaging rejects expired, development, store and enterprise profiles, uncovered
devices, a wrong bundle or certificate, simulator binaries, and unsupported nested
executables or symlinks, admitting only the expected device TailscaleKit framework,
signed without app entitlements before the app. It signs in the local keychain
without exporting the private key, checks the signature and exact entitlements, and
never installs an app, changes provisioning or uploads to TestFlight. Installation
still needs on-phone approval, and a signed IPA plus a reachable page is **not**
proof that the app installed, launched or passed device qualification.

`--keychain` is optional and scopes profile decoding and both signatures to that
existing keychain without changing shared defaults, trust or key access, which
suits a locked system default beside an unlocked login keychain.

## Scheduled phone updates

`just phone` delivers the newest green main to the registered iPhone through signed
ad-hoc distribution. `just phone local` tests main on this Mac without waiting
for GitHub Actions. For automatic local builds, set `"local_qualification": true`
in the private phone configuration and run `just phone install-watch`.
The private page offers the latest and previous builds. [DELIVERY.md](../DELIVERY.md)
covers the private configuration, early version check, source-derived build
number, immutable OTA fallback, in-place install and independent verification.
Delivery never uninstalls, resets credentials, launches the app or claims a silent
update.
