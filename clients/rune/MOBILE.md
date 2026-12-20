# phux on a phone

The phone app shares this client's Desk, terminal runtime and Rune view.
There are three hosts: the desktop-hosted `--phone` form, a native UIKit
app using upstream Rune's `embed::LayerHost` and Metal layer, and an Android
app under Rune's own Android host (`RuneActivity`), where Rune draws every
control and pairing lives in Rust (`src/handset`). No Rune fork is required.
See [Native iOS](./ios/README.md) and [Android](./android/README.md) for
building and qualification.
`--phone` runs the phone form: a 393×852 window over the same runtime as the
desktop, with every piece of the phone UI working against a live server.
Whatever Rune can't do on a phone yet is drawn by the app instead; those
stand-ins and remaining work live in [MOBILE_GAPS](./MOBILE_GAPS.md). The
[Rune upstream follower](upstream/README.md) reads both files on every run: it
swaps a stand-in out as soon as upstream ships what it waits for, and
prioritizes the next [native OpenCode session](./OPENCODE_NATIVE.md) task on
quiet runs.

Run it against a dev server on a temp socket, never the installed one
(see [Develop](./README.md#develop)):

```sh
cd clients/rune
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  cargo run -- --phone --socket /tmp/phux-test/s
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  cargo run -- --phone --socket /tmp/phux-test/s --snap phone.png --at 3 --size 393x852
```

Qualification (`cargo xtask qualify`) launches the phone form beside the
desktop one, so every CI build and release proves it draws a session.

## What works

| Piece | Where |
| --- | --- |
| Android app: Rune's own host loads `libphux_rune_android.so` (`cargo xtask android build`). Pairing links, enrollment, saved computers and the device key are Rust; the key is a P-256 PKCS#8 under Rune's Keystore-wrapped credentials. Rune draws the controls and menus, pads the safe area, raises the system keyboard for the terminal with the key bar riding it, sizes the chrome by the system's font size as iOS does by Dynamic Type, and serves paste, attach and links in-process; Back closes what is open and otherwise leaves | `android/`, `xtask/src/android.rs`, `src/handset/`, `src/mobile/rune_host.rs`, `src/ui/phone/riding.rs` |
| Native iOS app: signed simulator bundle with real terminal rendering; a linked device bundle is built in CI, not device-qualified | `xtask/src/ios/build`, `xtask/src/ios/qualify`, `ios/Sources/`, `ios/bridge/` |
| System text input through UIKit `UITextInput`; the desktop-hosted phone keeps its drawn keyboard | `ios/Sources/RuneInput.swift`, `src/desk/native_input/` |
| Composer on iPhone, available in Pane actions or from the pencil while typing. Return adds a line and the up arrow sends; a draft with line breaks asks first, and a refused or uncertain send keeps the draft. Panes on the connected server only; federated panes use direct input | `src/ui/phone/composer.rs`, `src/desk/phone/composer.rs` |
| Talk to Phux, the Action Button's voice action: in Settings › Action Button choose Shortcut › Phux › Talk to Phux. It listens, then starts Claude Code on what you said in a new session, on your default host in the folder last used there. Chips in the sheet aim it at another host ("Start here by default" makes one the default), another folder, or an existing session as dictation. A spoken lead-in does the same ("on powerhouse in tennis, add a login screen"); only real host and folder names are taken. The shortcut's optional Host and Folder make a button for one place. The older Dictate shortcut still works, and a session that isn't there gets a new agent instead | `ios/Sources/Talk.swift`, `ios/Sources/Dictation.swift`, `src/desk/phone/talk.rs`, `src/desk/phone/dictation.rs`, `xtask/src/ios/build/steps.rs` (`Metadata.appintents`) |
| Safe areas and keyboard avoidance from UIKit layout guides; the surface colour runs under the status bar and home indicator. The surface keeps its size as the system keyboard moves: the layout takes the keyboard's settled room at once (one terminal refit a show or hide), and the key bar, composer, find and notices ride the keyboard's drawn edge every frame on its own curve, the key bar riding it back down before it goes | `ios/Sources/App.swift`, `ios/Sources/KeyboardEdge.swift`, `src/desk/phone/ride.rs`, `src/ui/phone/riding.rs`, `src/mobile/host.rs`, `xtask/src/ios/build/steps.rs` |
| Host services an embedded runtime cannot reach: pasteboard, attachment pickers, links, haptics (Rune's `Tx::haptic`, played in order on generators prepared at touch-down), and a retryable failed surface | `src/mobile/host.rs`, `src/desk/phone/attach.rs`, `src/desk/phone/haptics.rs`, `ios/Sources/RuneView.swift` (`serve`), `ios/Sources/Haptics.swift`, `ios/Sources/Attachments.swift`, `ios/Sources/App.swift` |
| Direct QUIC/WSS connection with an iOS-held key, pinned certificates and a Keychain token | `src/mobile.rs`, `ios/Sources/NativeIdentity.swift`, `ios/Sources/ConnectionForm.swift` |
| Update over the earlier Swift app (`dev.phux.mobile`), carrying its last used computer | `ios/Sources/EarlierApp.swift`, `ios/Sources/EarlierHosts.swift` |
| Direct-install (ad-hoc OTA) packaging without TestFlight | `xtask/src/ios/build/ota.rs`, `ios/docs/build.md` |
| First-run pairing: Scan QR, Paste, or Tailscale discovery | `ios/Sources/OnboardingController.swift`, `ios/Sources/PairingFlow.swift`, `ios/Sources/TailscaleSetupController.swift`, `ios/Tailnet/`, `src/mobile.rs` |
| The terminal on its own ground, framed by 44-point controls in its theme's tokens. The grid sits 8 points inside the screen's edges, so column 1 clears the rounded corner, on 15-point lines at 13-point text unless Settings says otherwise | `src/ui/phone.rs` (`surface`), `src/ui/spatial.rs`, `src/ui.rs` (`PHONE_PAD`), `src/desk/phone.rs` (`LINE_HEIGHT`) |
| Liquid Glass on iOS for the top bar and page close buttons. Rune draws the accessory keys and the Sessions dock; UIKit supplies transparent touch and accessibility targets for hosted actions | `src/ui/phone/hosted.rs`, `src/mobile/host.rs` (`controls`, `press`), `ios/Sources/NativeControls.swift`, `xtask/src/ios/qualify/scene.rs` |
| Sessions shows tab and pane counts even when folded. Named tabs and splits group their panes under a searchable tab heading. A tap on the session folds the group, a tap on a pane opens it, and the session menu stays available when folded | `src/ui/phone/navigation/inventory.rs`, `src/ui/phone/navigation/section.rs` |
| VoiceOver, Switch Control and Voice Control over Rune's own pages: Rune's accessibility tree as UIKit elements in reading order, with activation, adjustable values, rotor actions, scrolling, page swipes and escape going back to Rune by key | `ios/Sources/RuneAccessibility.swift`, `ios/Sources/RuneAccessibilityTree.swift`, `src/mobile/accessibility.rs`, `xtask/src/ios/qualify/reader.rs` |
| Every pane of the active split tab in its real arrangement, with a spring camera on the focused pane | `src/desk/layout.rs`, `src/ui/spatial.rs` |
| Thumb swipes move between splits and briefly reveal a small pane map over the canvas. Pane actions offers a named pane picker | `src/desk/phone/spatial.rs`, `src/ui/spatial.rs` |
| One finger on the terminal: scroll with momentum, hold to select and copy, tap to open a link or click. A hold's lift, or a pointer's secondary click, offers Paste in the system edit menu. A paste is bracketed for a program that asked and returns a pane read back in history to live | `src/desk/phone/touch.rs`, `src/desk/mouse.rs`, `src/desk/links.rs`, `src/mobile/host.rs` (`secondary_click`), `ios/Sources/PasteMenu.swift` |
| Touch capture (`El::touch_drags_at_once`) for terminal gestures and the arrow pad | `src/ui/panes.rs`, `src/ui/phone/accessory.rs`, `src/desk/phone/spatial/tests/touch_ownership.rs` |
| Compact tab chips and an add button in the canvas dock; a session's several tabs keep theirs up beside a hardware keyboard, and the session overview names every tab. A close offers Undo as one small "↺ Tab closed" pill | `src/ui/phone/bars.rs`, `src/ui/phone/navigation/switcher.rs`, `src/ui/overlay/phone_toast.rs` |
| A split tab shows one pane at a time: a chip per pane and + to split again sit above the tab chips and stay up beside a hardware keyboard; with them tucked away for the on-screen keyboard the header says which pane (`pane 2/3`) | `src/ui/phone/bars.rs` (`pane_pills`), `src/desk/phone/spatial.rs` |
| Close Tab hides the tab and offers Undo in a pill for as long as the Undo time limit, bringing back the same live panes; leaving the app ends what was closed | `src/desk/tabs/reopen.rs`, `src/mobile/host.rs` |
| Accessory key bar while typing: commands, modifiers and latches, arrows, Paste (into the composer's draft too), a drag pad (accelerated by finger speed, repeating while held out from where it landed; a tap shows how), Hide keyboard and Return where the system keyboard doesn't provide it. Hardware-only typing (`GCKeyboard`) gives its rows to the terminal; showing the software keyboard keeps the bar and composer toggle available even with hardware attached. The first three launches nudge the key strip sideways and play a finger over the pad | `src/ui/phone/accessory.rs`, `src/desk/phone.rs`, `src/desk/phone/pad.rs`, `src/desk/phone/lessons.rs` |
| Find, docked above the key bar | `src/ui/phone/find.rs`, `src/desk/find.rs`, `src/test_support/review/navigation.rs` |
| Drawn keyboard for the desktop-hosted phone | `src/ui/phone.rs`, `src/desk/phone.rs` |
| PTY resize waits for 120 ms of grid stability; a pane coming on screen sends the stage's size in the poll that shows it (again, if another client took it back) and shows its ground, not the old grid clipped, until that size comes back (at most 0.4 s) | `src/desk/phone/refit.rs`, `src/desk/frame.rs`, `src/ui/panes.rs`, `ios/bridge/src/host.rs` |
| Typing into rename, machine setup and inbox reply sheets; machine setup keeps the field editable and its action unavailable with a blank address or while setup is pending | `src/desk/native_input/`, `src/desk/phone/runtime/sheets.rs`, `src/ui/phone.rs`, `src/ui/machines.rs` |
| Inbox as a bottom sheet with typed, ACP and approval answers | `src/ui/inbox.rs`, `src/ui/questions.rs`, `src/ui/inbox/tests.rs`, `VISUAL_REVIEW.md` |
| Structured agent form renderer | `src/ui/questions.rs`, `src/ui/questions/phone_tests/form/` |
| Inbox reply delivery: a Send control, receipts, and drafts kept on a refused or unconfirmed answer | `src/desk/inbox.rs`, `src/ui/inbox/tests/delivery.rs` |
| Command palette as a searchable page of touch rows | `src/palette/`, `src/ui/palette/` |
| Stage placeholders while choosing, connecting, opening or failing | `src/ui/status.rs`, `src/ui/status/phone.rs`, `src/ui/panes.rs` |
| Settings: category drill-down, bottom search, live theme preview, Labs | `src/ui/settings.rs`, `src/ui/settings/`, `src/desk/settings.rs`, `src/desk/settings/labs.rs`, `ios/Sources/App.swift` (`configHome`) |
| Hosts, What's new and rename as bottom sheets at phone width | `src/ui/controls.rs` (`Sheet`), `src/ui/machines.rs`, `src/ui/inbox.rs`, `src/ui/status.rs` |
| Reconnect banner with full-width Retry and Pair again | `src/ui/status/phone.rs`, `src/desk/phone/runtime/navigation/render/reconnect.rs` |
| In front, the app redials about once a second for the first 30 s of an outage, and on a restarted server it restores the session's ended panes itself ("Restoring panes…") and opens one; Restore stays the fallback | `src/desk/link/retry.rs`, `src/desk/link/standing.rs`, `src/desk/sessions.rs` (`restore_session`) |
| Notices above the composer and keyboard, one at a time, the focused pane's question under the front one in the same stack | `src/ui/overlay/phone_toast.rs`, `src/ui/inbox/inline.rs`, `src/desk/phone/runtime/composer/toasts.rs` |

## Stand-ins and next steps

What the phone build stands in for until upstream or device work replaces
it, and the phone work that needs no upstream, are in
[stand-ins and next steps](./MOBILE_GAPS.md).
