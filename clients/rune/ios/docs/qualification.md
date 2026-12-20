# Native qualification

Back to [The phux app on iOS](../README.md).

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
[composer Send](../connection-diagnostics.md) must settle delivered, clear its
draft and show closed output in that same selected-grid tree. It is never
retried once queued. Qualification records the element tree/report/screenshot
and all UIKit contract groups (`INPUT_CONTRACTS` in `xtask/src/ios/qualify/reports.rs`), and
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
minutes, and records the query times in `settle.json`. After installation,
the same check must span at least 15 seconds of consecutive prompt replies.
A slow query restarts that window. This second phase uses only the time left
in the original five minutes and records `settle-installed.json`. Still slow
at the budget, it says so on stderr and continues under the per-command deadlines.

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
capture-health receipts. See [Connection diagnostics](../connection-diagnostics.md)
for the capture boundary, retention checks and first-failure policy.

**Evidence boundary:** calling the UIKit input override is not physical
keyboard, autocorrect, dictation or CJK IME automation. A simulator screenshot
and device link are not real-device GPU, battery, accessibility or TestFlight
proof. The reusable Rune CI lane requires native simulator qualification over
both paired QUIC and WSS (enrolling over QUIC in either case),
as well as the existing desktop and desktop-hosted phone checks.
