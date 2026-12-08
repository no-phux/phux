# Native Rune on iOS

UIKit owns the scene, safe-area/keyboard layout guides, display link,
system text input and Keychain. Upstream Rune's `embed::LayerHost` owns the
Metal surface and the existing Phux `Desk`/phone view. There is no framework
fork, duplicate terminal renderer, winit mobile loop or desktop CLI bootstrap.

For native held-menu callback ownership, see [Native menus](./NATIVE_MENUS.md).

## Build and qualify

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

Another app identity: [Distribution](./DISTRIBUTION.md).

### Direct installation without TestFlight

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

### Scheduled phone updates

`just phone` puts the newest green main on the registered iPhone using
signed ad-hoc distribution and its existing paired-device connection, not
TestFlight; `just phone install-watch` does it every time main moves.
[DELIVERY.md](./DELIVERY.md) defines the private configuration, early
installed-version check, source-derived build number, immutable OTA
fallback, in-place install and independent verification. No uninstall,
credential reset, app launch or silent-OTA claim is part of delivery.

### Native qualification

`ios qualify` creates and deletes its own exact simulator UDID, selects a
compatible available runtime/model pair, and owns a same-source server on a
short temporary socket with clean configuration. All commands are bounded.
It mints a one-use ticket on a private `paired` server, imports the QR payload
through the canonical Rust parser and native confirmation operation, enrolls
through the shared runtime using a simulator Keychain-held P-256 signing key, then dials
QUIC with the issued client certificate, pinned authority and token. Pairing
secrets travel through a private app-container file, not launch arguments,
logs or evidence artifacts. It injects a command through the actual UIKit
`insertText` entry, requires
the returned marker in a real terminal grid and presented frame. The initial
composer send also requires its closed output marker in that same selected-grid
tree before readiness is written; a live delivery receipt or encoded command
echo cannot replace presented output. Send waits for a fresh input-ready observation;
once queued, it is never retried. It records the element tree/report/screenshot
and twenty-two UIKit contract groups, and
publishes success only while the terminal is currently input-ready, with zero raw
refusals and any claimed composer receipt empty and nonpending. Retained traces
validate every raw injection's same-attempt readiness; lifecycle receipts require
strict types and the exact fresh background-frame baseline. It
backgrounds/resumes the app through the OS. Once the retained grid is visible,
the probe types an encoded `printf` and Enter through the resumed UIKit editor.
The selected terminal's presented grid must show the closed
marker generated for that background transition. The report must also say the surface
shows its drawable at the screen's scale: Rune reports its own geometry, not
how the layer presents it. A fresh process then reconnects from
saved settings and the same Keychain key, with no ticket or pairing payload.
Backgrounding activates the simulator's already-running Home screen, not a
cold Settings process. Fresh UIKit receipts and a later presented frame still
prove the real OS transition; launch success alone never qualifies it.
After the first terminal screenshot the runner posts a Darwin notification
inside its simulator; the probe records the top bar's UIKit Liquid Glass
controls, taps the real glass back button, and reports once the Sessions
page has removed the covered bar's glass and shown its own glass dock and Done
(`rune-glass.json`, `ios-glass-sessions.png`). A second walks
VoiceOver elements (`rune-reader.json`). It never adopts a user's simulator
or production socket. Qualification-only socket/command launch arguments
are compiled out on devices.

The simulator-only `native-control-stability` contract runs actual glass controls
on private UIKit views, without changing Rune's window or input. It requires
100 identical updates to make no hierarchy reorder calls, while preserving
changed order, removal, overlap hit testing, new non-control views, duplicate ids
and changed appearance. Its receipt is required on both initial and resumed
qualification. This guards redundant native layout work; it does not establish
an exclusive cause of hosted simulator stalls or replace the live glass,
rendering, paired-input and OS-lifecycle checks.

The surface keeps its size as the keyboard moves; each frame reports its
settled and drawn edges (`KeyboardEdge.swift`). Layout-driven frames present
in UIKit's Core Animation transaction; display-link frames do not. An unavailable drawable keeps
an owed frame, retried with backoff up to 250 ms while active and visible,
instead of abandoning it after three attempts. Exposed space during resize
uses the last drawn frame's ground, not the launch colour.

The shared runtime holds every terminal presentation during DEC 2026
synchronized output, including independent views and on-demand catch-up.
It keeps the last committed frame until the end marker; a one-second
watchdog on the connection driver's deadline lane releases a missing end
marker and wakes the consumer even without more terminal output.

The initial launch never requests termination: the fixture owns a newly
created simulator with a freshly installed app, so no previous process can
exist. This avoids a redundant SpringBoard termination/registration round
trip on cold CI images. All launch deadlines and the real paired input and
lifecycle requirements remain unchanged.

The newly created simulator boots through one `bootstatus <owned-UUID> -b`
operation under the existing 240-second boot-readiness deadline. Apple's `-b`
boots the device if needed and monitors until boot completes. There is no
separate `boot` RPC or its preliminary generic 30-second cutoff; the sequential
boot-command allowance decreases from 270 to 240 seconds. A failed boot still
fails qualification, with owned cleanup and no state-changing retry.

A just-booted simulator keeps doing first-boot work for minutes after
`bootstatus` returns; on CI runners install, launch and `launchctl` calls in
that window took 20-130 seconds and the app's 18-second connect budget ran
out. Before installing, the fixture waits until three consecutive
`launchctl list` queries each answer within two seconds, for at most five
minutes, and records the query times in `settle.json`. Still slow at the
budget, it says so on stderr and continues under the per-command deadlines.

Settling is no guarantee: `simctl` can still stall for minutes. Liveness
checks the host PID `simctl launch` reported under the owned device directory,
not `launchctl`; waits check their deadline before liveness.

Cold CoreSimulator registration can outlast installation. Container acquisition
uses bounded timeout-only retries (at most three 60-second attempts) and must
return an existing absolute directory. The fixture retains that Documents path
instead of asking LaunchServices again after launch. Each command records its
duration, deadline and success without credential contents. Application launch,
report and lifecycle deadlines are unchanged; no failed app assertion is retried.
Command stdout and diagnostic stderr are stored separately so service warnings
cannot be mistaken for an app-container path or JSON response.
Report and tree validation reads the retained evidence copies, so the files
uploaded by CI are the exact documents that passed qualification.

Simulator qualification retains payload-free connection traces and sealed
capture-health receipts. See [Connection diagnostics](./connection-diagnostics.md)
for the capture boundary, retention checks and first-failure policy.

**Evidence boundary:** calling the UIKit input override is not physical
keyboard, autocorrect, dictation or CJK IME automation. A simulator screenshot
and device link are not real-device GPU, battery, accessibility or TestFlight
proof. The reusable Rune CI lane requires native simulator qualification over
both paired QUIC and WSS (enrolling over QUIC in either case),
as well as the existing desktop and desktop-hosted phone checks.

## Connect

The app is iPhone-only for now: a fixed portrait form, declared as such in
the bundle (`UIDeviceFamily` 1) and its asset catalog. It opts out of the
phone's 60 Hz display-link cap (`CADisableMinimumFrameDurationOnPhone`).
Setup is dark on a light-mode phone too, alerts included, like the terminal
behind it.

First run offers **Scan pairing QR**, **Paste pairing link**, and **Find with
Tailscale**. On your computer, `phux pair --enroll` prints the code and link.
Scan the QR, or paste its whole link: the row's Paste button never asks, and
tapping the row itself reads the clipboard behind the system's one prompt. An
empty clipboard or anything that is not a pairing link is answered with an
alert, never silence.

A staged pairing takes the whole screen: **Pair with _name_?**, the host it
will connect to, a filled **Pair & Connect** button and **Cancel**. The other
ways to connect are hidden until that is answered, and nothing is enrolled or
replaced before the button. Enrolling shows progress alone. No endpoint, pins,
token or ticket transcription is needed. The old credential fields remain
**Advanced setup**, labelled, where **Enroll & Connect** saves and opens the
computer in one step.

A pairing that fails interrupts with an alert, an error haptic and a VoiceOver
announcement, worded by what went wrong: the computer could not be reached
(the same code is offered again), the code expired or was already used, this
phone could not create its key, or anything else. The raw error is never
shown; the class is recorded as `enroll_unreachable`, `enroll_code_rejected`
or `enroll_device_key` in the support file described below. A valid scan and a
completed pairing answer with a success haptic.

Once a computer is saved the screen is titled **Change computer** and lists
every paired computer: tap one to open it, swipe to forget it. Pairing adds
one; the Swift app's update carries all it can. Names live beside them.

The camera requires permission and supported hardware; denied/unavailable
camera access leaves Paste available. The scanner always shows what to scan,
says so in the same caption when a code is not a pairing code, keeps scanning,
and offers the flashlight where the phone has one. Cold and warm `phux-rune://connect?…` links use the same confirmation
path. Rune does not claim the other mobile app's `phux` scheme or HTTPS
Universal Links. Current and legacy Phux pairing URLs can be scanned/pasted.
Every import is bounded, rejects ambiguous credentials and stages a complete
candidate without borrowing trust or secrets from an existing connection.
Direct QUIC-only links are accepted without inventing a WebSocket fallback.
Qualification covers the actual Swift SSH-document converter through the C/Rust
importer, as well as live QUIC-only import and enrollment. A rejected import is
reported before leaving the Tailscale picker; obtaining a code is not success.

### Find with Tailscale

Sign in inside Rune and choose an online Mac or Linux computer. Rune adds
its own discovery-only node to your tailnet; this is separate from the
installed Tailscale app. Device approval, ACL visibility and device limits
still apply. Discovery runs while its picker is open; local node state is
excluded from backups and SDK log uploads are disabled before startup.
**Sign out of discovery** leaves the Tailscale app signed in and this phone
paired. Rune closes Tailscale's sign-in page itself once sign-in or approval
lands. Rows that cannot be chosen say why and do not respond: an offline
computer, one that is not a Mac or Linux machine, a connected VPN.

The installed Tailscale app **must also be connected to the same tailnet**:
SSH, enrollment and terminal sockets use that VPN, not the embedded directory.
Enter the computer's local account name, not its owner's Tailscale email.
Rune remembers only account names that completed SSH, never guessed email
prefixes or passwords. Tailscale SSH can authenticate without a
password and may ask for a browser check. Ordinary SSH can use a one-time
computer login password, never persisted—not an Apple ID password or phone
passcode. The request cannot be sent with a blank account name. Failed setup
shows an alert that can retry, go back to scan or paste, or simply be read;
so does choosing a computer while the Tailscale app is off. Credential-free phase/error codes stay locally in
`Documents/rune-onboarding-status.json` for support and are excluded from
backups; no raw SSH output, password, token, ticket or banner is recorded.
Host keys come from the authenticated netmap for
Tailscale SSH. Ordinary SSH additionally requires the full MagicDNS name to
resolve through the phone's VPN to the selected netmap address; without that
same-tailnet proof, use QR instead. A discovered IP alone is never Phux trust.

SSH only locates an existing Phux and requests `pair --json --enroll` from its
running server. It does not install, upgrade or start a server. A computer
without SSH access or a running paired QUIC listener can use QR after that
server is configured. The returned link goes through the same parser and
explicit **Pair & Connect** confirmation as a camera scan.

Enrollment runs off the UI thread through the shared runtime;
it checks the issued chain against the pinned CA and device public key.
Tickets are never saved. On devices, the private key stays in the Secure
Enclave; the simulator uses a Keychain-held `SecKey`. No private key enters
Rust. Each enrollment uses a fresh key; failed/cancelled staged keys are
removed and old working identities preserved.
If saving an issued identity fails, Retry saves that same identity rather
than consuming the one-use ticket again.
If a locked Keychain prevents removal, the public key tag is queued for
cleanup on the next activation; the original enrollment error is retained.
Replacing the saved endpoint retires its old token only after the new
credential is saved. Deferred cleanup never stores a ticket or private key.

After enrollment, the same identity can dial `wss://host/path`.
Non-loopback targets require pin, token and an enrolled client identity.
Plain `ws://` is accepted
only on loopback for local development. Credentials in URL userinfo/query
and fragments are rejected. The token lives in Keychain with
`WhenUnlockedThisDeviceOnly`; endpoint, public pin and session use preferences.
The issued public chain and key tag are preferences, not private key material.
Keychain failures are shown, not silently downgraded. Pairing credentials
are never included in qualification reports.

No native path starts `phux server --ensure`, discovers a phone-local CLI, or
runs the desktop binary updater. The SSH setup step locates the CLI only on
the explicitly selected computer. Reconnect retains the native target and trust.
Before pausing rendering, the scene withdraws terminal focus and reports
previously visible panes out of view. Worker wakes dispatch
onto the main queue, and display scheduling honors Rune's motion/deadlines.
Qualification waits for explicit native background/resumed-frame reports,
not a guessed delay after switching apps.

## Input ownership

See [Native input](./NATIVE_INPUT.md) for editor ownership and accessory keys.

Remaining qualification/integration is tracked in Beads: provisioned device
and TestFlight, OS-driven keyboard/IME tests, physical-camera recognition and
real-device Tailscale sign-in/SSH qualification,
on-device VoiceOver, file/image clipboard, physical-device haptics,
hardware-keyboard repeat, landscape and Android. See [MOBILE.md](../MOBILE.md) for the desktop/native distinction.
