# Connect

Back to [The phux app on iOS](../README.md).

The app is iPhone-only for now: a fixed portrait form, declared as such in
the bundle (`UIDeviceFamily` 1) and its asset catalog. It opts out of the
phone's 60 Hz display-link cap (`CADisableMinimumFrameDurationOnPhone`).
Setup and its alerts take the app's appearance: the terminal theme's mode
once a terminal has drawn, the phone's own before. Only the camera scanner
stays dark.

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
path. This app does not claim the other mobile app's `phux` scheme or HTTPS
Universal Links. Current and legacy Phux pairing URLs can be scanned/pasted.
Every import is bounded, rejects ambiguous credentials and stages a complete
candidate without borrowing trust or secrets from an existing connection.
Direct QUIC-only links are accepted without inventing a WebSocket fallback.
Qualification covers the actual Swift SSH-document converter through the C/Rust
importer, as well as live QUIC-only import and enrollment. A rejected import is
reported before leaving the Tailscale picker; obtaining a code is not success.

## Find with Tailscale

Sign in inside the app and choose an online Mac or Linux computer. The app adds
its own discovery-only node to your tailnet; this is separate from the
installed Tailscale app. Device approval, ACL visibility and device limits
still apply. Discovery runs while its picker is open; local node state is
excluded from backups and SDK log uploads are disabled before startup.
**Sign out of discovery** leaves the Tailscale app signed in and this phone
paired. The app closes Tailscale's sign-in page itself once sign-in or approval
lands. Rows that cannot be chosen say why and do not respond: an offline
computer, one that is not a Mac or Linux machine, a connected VPN.

The installed Tailscale app **must also be connected to the same tailnet**:
SSH, enrollment and terminal sockets use that VPN, not the embedded directory.
Enter the computer's local account name, not its owner's Tailscale email.
The app remembers only account names that completed SSH, never guessed email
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
