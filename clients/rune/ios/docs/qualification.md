# Native qualification

Back to [The phux app on iOS](../README.md).

`ios qualify` creates and deletes its own exact simulator UDID, picks a compatible
runtime and model, and owns a same-source server on a short temporary socket with
clean configuration. Every command is bounded, and it never adopts a user's
simulator or production socket.

## What a run proves

1. **Pair, enroll and connect.** Mints a one-use ticket on a private `paired`
   server, imports the QR payload through the canonical Rust parser and native
   confirmation, enrolls with a simulator Keychain P-256 key, then dials QUIC with
   the issued certificate, pinned authority and token. Pairing secrets travel in a
   private app-container file, never launch arguments, logs or evidence.
2. **Input and Send.** Injects a command through the real UIKit `insertText` entry
   and requires its marker in a live terminal grid and presented frame. The initial
   [composer Send](../connection-diagnostics.md) must settle delivered, clear its
   draft and show closed output in that grid, and is never retried once queued.
3. **Evidence.** Retains the element tree, report, screenshot and every UIKit
   contract group (`INPUT_CONTRACTS` in `xtask/src/ios/qualify/reports.rs`), and
   publishes success only while the terminal is input-ready, with no raw refusals
   and any claimed composer receipt empty and nonpending.
4. **OS background and resume.** Backgrounds and resumes the app through the OS, then
   types an encoded `printf` and Enter through the resumed UIKit editor; the
   presented grid must show that transition's closed marker, and the report must say
   the surface shows its drawable at the screen's scale. Backgrounding activates the
   simulator's already-running Home screen, not a cold Settings process, and launch
   success alone never qualifies it.
5. **Fresh reconnect.** A fresh process reconnects from saved settings and the same
   Keychain key, with no ticket or pairing payload.
6. **Liquid Glass and VoiceOver.** After the first terminal screenshot the runner
   posts a Darwin notification inside its simulator; the probe records the top bar's
   Liquid Glass controls, taps the real glass back button, and reports once Sessions
   has replaced the covered bar's glass with its own glass dock and Done
   (`rune-glass.json`, `ios-glass-sessions.png`). A second probe walks VoiceOver
   elements (`rune-reader.json`).
7. **Everyday gestures, over 2.0 only.** The probe pastes, makes a tab, swipes back,
   holds a finger still to copy words (`rune-paste.json`, `rune-hands.json`) and says
   yes in the Inbox (`rune-answer.json`) to a guest of the server that has to ask; the
   guest's own command must then succeed. Over 1.x the runner says that it skips them.

Qualification-only launch arguments are compiled out on devices.

The simulator-only `native-control-stability` contract runs real glass controls on
private UIKit views without touching Rune's window or input: 100 identical updates
must make no hierarchy reorder calls, while changed order, removal, overlap hit
testing, new non-control views, duplicate ids and changed appearance still work. Its
receipt is required on initial and resumed runs, guarding redundant layout work
without explaining simulator stalls or replacing the live checks.

## Rendering, keyboard and output

The surface keeps its size as the keyboard moves and reports each frame's settled
and drawn edges (`KeyboardEdge.swift`); an unavailable drawable keeps an owed frame,
retried with backoff up to 250 ms while active and visible. During DEC 2026
synchronized output the shared runtime holds every terminal presentation until the
end marker, with a one-second watchdog releasing a missing one.

## Simulator fixture behavior

- **Launch and boot.** The fixture never requests termination, because it owns a
  newly created simulator with a freshly installed app and no earlier process can
  exist. One `bootstatus <owned-UUID> -b` runs under the 240-second boot-readiness
  deadline, and a failed boot fails qualification with owned cleanup and no retry.
- **Settling.** A just-booted simulator keeps doing first-boot work for minutes, and
  on CI install, launch and `launchctl` took 20–130 seconds while the app's
  18-second connect budget ran out. Before installing, wait until three consecutive
  `launchctl list` queries each answer within two seconds, for at most five minutes,
  recording them in `settle.json`; after installing, the same check must span 15
  seconds of consecutive prompt replies and record `settle-installed.json`. Still
  slow, it says so on stderr and continues under the per-command deadlines.
- **Liveness and container.** `simctl` can stall for minutes after settling, so
  liveness checks the host PID `simctl launch` reported under the owned device
  directory. Container acquisition retries at most three 60-second attempts and must
  return an existing absolute directory, which the fixture then retains. Command
  stdout and diagnostic stderr stay separate so service warnings cannot be mistaken
  for an app-container path or JSON.
- **Retained evidence.** Report and tree validation read the retained copies, so the
  files CI uploads are the exact documents that passed.

Simulator qualification retains payload-free connection traces and sealed
capture-health receipts; [Connection diagnostics](../connection-diagnostics.md)
documents the capture boundary, retention checks and first-failure policy.

## Evidence boundary

Calling the UIKit input override is not physical keyboard, autocorrect, dictation or
CJK IME automation, and a simulator screenshot plus a device link are not real-device
GPU, battery, accessibility or TestFlight proof. The Rune CI lane requires native
simulator qualification over paired QUIC and WSS (enrolling over QUIC either way),
plus the existing desktop and desktop-hosted phone checks.
