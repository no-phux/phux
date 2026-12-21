# Visual review

How a change to the app shows it improved a real task, not just kept its pixels.
Target feel: calm, native Mac/iOS ergonomics — nested radii, inset separators,
no solid red blocks, no log-line copy, and phone controls at least 44×44 pt.
Judge against a real live build whenever possible, not gallery frames alone.

## Fast UI loop

`just ui-test` builds once and runs 117 all-feature tests on macOS and Linux
(114 elsewhere) on two threads. Missing, renamed or ignored tests fail the sweep.
`just rune-check` also runs them. To replay only the native menu, run this in
`clients/rune`: `cargo test --locked --all-features --lib test_support::ui_cycle::native_menu`.

The handset tests cover the empty welcome, Android Back and Escape handling,
pairing review, enrollment, and recovery after a failed save. They tap Paste
with an in-memory clipboard, dismiss the error and check that retry saves
the same identity. Taking jobs directly from the pairing flow leaves button
dispatch for Confirm and Retry, network enrollment, persistent storage and
OS event delivery to separate checks.
The handset tests use an embedded Desk with in-memory preferences and
credentials. The full suite separately checks launch and persistence.
Back cancels adding or forgetting a computer while the list stays open.
The saved list and active computer stay unchanged. The terminal receives
no key, paste, mouse or focus input.

Settings tests change notification and hover preferences independently, pick
a font in Rune's menu, and check pairing restrictions and search scroll position
on desktop and phone. Pairing uses fixture data; no enrollment takes place.

Interface size stays out of phone Settings, search and the palette. Desktop
checks cover zoom steps, accessibility actions and the 80–200% limits.

Notification tests follow the same question and toast through all four desktop
corners, check update placement, Find and error accessibility, and check phone
stack order and separate 44-point actions at large text sizes.

Eight Rune host tests cover drawn controls versus iOS overlays, a held
session menu, clipboard paste, copy and link requests, keyboard focus,
keyboard dismissal, Back followed by Escape, and system bar insets.
They use a memory clipboard and capture URL requests without opening them.

Find Tab checks offscreen names, exact tab numbers, no matches and keyboard
wrap to row 73. A stale result cannot open a replacement tab with the same
name and terminal.
Tab previews check hover delay, immediate movement between tabs, press
dismissal, reduced motion and disabled previews. Replacing a tab in place
during the delay cannot give its replacement the pending preview.

The session tests move an OpenCode conversation to another terminal while
keeping its resource and conversation IDs. On return, desktop restores the
original terminal and phone opens the listed terminal. On phone, a downward
swipe preserves an edited session name. Restoring the original name lets
the same swipe dismiss the sheet.

The phone key bar tests cover pinning, scrolling, drag speed, repeat and
cancellation. Tapping the arrow pad shows a lesson without sending input.
Dragging one step right and back sends Right then Left. Lifting at the
starting point leaves the lesson stopped. The full suite also checks the
automatic lesson and its launch limit.

Beyond the catalogs below, the sweep checks keyboard and pointer help,
phone toast dismissal and multiline draft cancellation, source wrapping
and copy, document accessibility labels, predictive echo and terminal
screen-reader output. On macOS and Linux it also checks sidebar widgets,
the plugin permission prompt and a Lua picker. The prompt reads a temporary
manifest and scripts; the Lua worker loads a temporary `init.lua`.

Phone actions open Galaxy or Settings. Cancelling the close dialog sends
no close command. Desktop and phone offer Undo until the close expires. Reconnect
releases a held selection or program drag without copying or replaying input.
The phone switcher keeps its preview across reconnects, offers Sessions
when the selected session disappears, and stops waiting after a failed read
or when there are no panes. The composer keeps a newer draft when an older
send completes. Returning from a live OpenCode timeline opens its parent
terminal. A keyboard hidden by the timeline comes back on return.
With the OpenCode prompt focused, Back, More and Switcher preserve the
draft. Back cancels composition and rejects stale edits. The sweep also
checks blocked navigation behind dialogs, search, pickers and stale fields,
plus the read-only and Done paths.

The identity sheet checks glyph order and stack depth in light and dark
mode. Inventory tests check family counts, geometry and exporter routing,
including ten OpenCode launch frames, without painting them.

The fixtures drive `Desk` and the app view against in-memory clients.
`src/test_support/ui_cycle.rs` replays session holds and server changes,
reads ordered element keys before GPU paint and answers the native menu
request from that run. It compares rows, haptics and decisions, not request
numbers. Machines starts open to avoid reading the host's SSH config.

On macOS and Linux the catalogs below cover 91 overlapping entries.
Three native menu traces check exact pane order after reorder and fold, rejection after removal,
and a second hold on the same row that supersedes the first request.
Native menu tests also check the offered actions, anchor, satellite limits,
late answers, reconnects, app inactivity and changes of target or server.

| Catalog | States checked |
| --- | --- |
| Settings (15) | Appearance, Terminal, Notifications, Remote hosts, Labs, Developer, About on both forms; Keyboard on desktop only |
| Phone (7) | Actions, Switcher, Sessions populated, empty, no matches with search recovery, loading and unavailable |
| Phone connection (6) | Opening, quiet dial, slow dial, delayed recovery actions, unreachable computer and reconnecting over a retained terminal |
| Terminal recovery (2) | Desktop and phone keep the first row visible through a disconnect, suppress typing while offline and send one key to the recovered pane |
| Phone grid (3) | Lift after holding a URL copies the full link; a tap restores the keyboard or sends a left press and release to the tracking program |
| Desktop clipboard (5) | Escape preserves the clipboard, release copies the selected text, a stale pane rejects paste, a second paste cannot overtake a pending one and Find keeps field edits out of the terminal |
| ACP answers (4) | Cancelled touches on Submit and Cancel preserve the draft on two phone sizes with the keyboard shown and hidden; desktop clicks send exactly one matching native answer each |
| Desktop overlays (14) | Palette, sessions, no match, resize, matches; context menu; find, long query, miss; toast, error, inbox, news, empty inbox |
| Sheets (7) | Machines and news on both forms; chief, grant and raw relaunch on desktop |
| Palette (10) | Empty, typed, no match, themes and sessions on both forms; switching sessions opens the phone's own Sessions page |
| Desktop onboarding (6) | Welcome, Look, Agents, Migrate, Machines and Done; Escape from Machines skips Migrate when no agent can migrate |
| OpenCode (6) | Desktop endpoint lookup and access denial; phone Sessions row before authorization and transcript over injected live lanes; with no conversation, searching for OpenCode and pressing Enter on desktop or tapping on phone requests a launch in the exact session and folder |
| Surface transitions (6) | Close Settings back to Galaxy on both forms, cancel a partial Sessions pull, focus and dismiss Rename, and on macOS/Linux dismiss extension diagnostics back to a terminal popup |

These samples exercise all 15 `desk::surfaces::Surface` variants on macOS
and Linux. That enum covers floating surfaces. The fast loop samples
in-pane states and feature dialogs and does not cover every combination
of size, theme, locale or animation. Keep `just rune-motion`, visual review and platform
qualification for timing, pixels, gestures and host behavior. The iPhone
shares this Rune view; these tests do not run UIKit, Metal or the separate
Android Compose app.

## Review frames

```sh
just rune-review /absolute/fresh/before
# implement and test, then:
just rune-review /absolute/fresh/after
```

The recipe claims the fresh directory, paints every review frame with the
same run as `just rune-snap` (each `*_visual_review_frames` test, through
the real Rune `Runtime<Desk>`/GPU exporters), then packages the reviewed
families (inbox, settings, navigation, palette, resources, terminal): PNGs,
element/accessibility trees, `manifest.json`, `index.html` and a
`judgments.md` to fill in. It refuses an existing output or one inside the
Git worktree, and fails on any missing, malformed or mis-sized case. The
packager is `src/test_support/review/`, and `review/inventory.rs` is the
matrix: add a case there and to the nearest exporter when a flow lacks one.
`cargo test` checks that every case names a real exporter. Behavior (focus,
hit bounds, input ownership, drafts) is asserted by the Rust tests beside
each exporter.

The `terminal` family is the grid itself (`src/grid/review.rs`): VT torture
screens (box drawing, Powerline seams, blocks and mosaics, underline styles,
scripts and fallback, the 256 colours, each cursor shape) in the house dark
and light themes and Nord, at 1x and 2x. `just rune-snap DIR terminal_rendering` paints
only it; judge a rendering change by its before/after frames there.

Families outside the package (gallery, onboarding, toast, composer, …) are
in the same output directory, unpackaged: shared phone notice layout, for
one, is `toast/`.

## Material checks

Compare `gallery/window-{light,dark}.png`, `gallery/palette-{light,dark}.png`
against the same theme before the change. The pane and selection should
have distinct edges without competing with focus. Check the palette rim
against **both** the panel and the dimmed window, especially halfway down
the light panel. The search field should look recessed, its footer keys
raised. Labels should sit on the unshaded part of each face.

In `gallery/phone-terminal-typing.png`, compare the narrow modifier keys,
letters and wide space bar. Keep the caps clear of the scrolling cue. Check
forced colours, increased contrast and reduced transparency without the
extra finish. The two small GPU probes in `ui::tokens::finish::tests` check
light direction and flat fallback; compare `terminal/*.png` separately to
confirm chrome changes don't tint the grid.

## Judging

Tests establish behavior and geometry, not an aesthetic score. Look at the
images and say whether the task got easier. Fix real friction, not arbitrary
cosmetics; no new framework, AI dependency or scoring system.

| Category | Questions for before/after judgment |
| --- | --- |
| Alignment and spacing | Are related items aligned/grouped with consistent, economical margins? |
| Hierarchy and readability | Are the next action, names and status clear without decoding icons/chords? |
| Density and responsive layout | Do long names, wrapping, scrolling and the last row work at small sizes? |
| Navigation and discoverability | Can users find actions, orient themselves and leave without losing work? |
| Input and touch ergonomics | Are phone targets at least 44×44 logical points, separated and reachable? Is input ownership correct? |
| Feedback, empty/error/loading | Are state and next safe action clear without raw errors or secrets? |
| Motion and perceived responsiveness | Is response immediate without jumps/stale frames, including reduced motion? |
| Accessibility and contrast | Are names, roles, focus and contrast clear in both themes, without colour-only status? |

Preserve the command palette, terminal input ownership, literal pane
arrangement, native safe areas and production isolation. Headless frames are
not UIKit, IME, VoiceOver or physical-device proof, and this gallery never
replaces `just rune-check`, packaged or native qualification.
