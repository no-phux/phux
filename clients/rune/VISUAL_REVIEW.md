# Visual review

Repeat the same task before and after the change. Use a live build when
possible. Check spacing, nested corners and inset separators. Keep phone
targets at least 44×44 pt. Avoid solid red blocks and raw log messages.

## Fast UI loop

```text
just ui-test → just rune-review → compare frames and accessibility trees
                                       ↓
                                  judgments.md → independent review
```

`just ui-test` builds once and runs the curated all-feature sweep on macOS and
Linux (smaller set elsewhere) on two threads; the script enforces its case
count and rejects missing, renamed or ignored tests. `just rune-check` also
runs them. Replay only the native menu with `cargo test --locked
--all-features --lib test_support::ui_cycle::native_menu` in `clients/rune`.

Fixtures drive `Desk` and the app view against in-memory clients.
`src/test_support/ui_cycle.rs` replays session holds and server changes, reads
ordered element keys before GPU paint and answers the native menu request from
that run; it compares rows, haptics and decisions, not request numbers.
Machines starts open to avoid reading the host's SSH config. The sweep covers
handset welcome/enrollment/recovery and Back/Escape leaving input untouched;
Settings preferences, pairing, search scroll and zoom limits; notifications and
phone touch targets; drawn controls vs iOS overlays, clipboard/link requests,
focus/dismissal, Back+Escape and insets; Find/Tab previews; OpenCode session
moves, drafts, reconnects and read-only/Done paths; phone key-bar controls and
practice, Galaxy/Settings actions, close Undo, reconnect cleanup, stale results
and blocked navigation behind dialogs/pickers/fields; plugin prompt and Lua
picker on macOS/Linux. Full launch/persistence, UIKit/Metal and Android Compose
remain separate checks.

On macOS/Linux the catalogs below cover overlapping entries. Three native menu
traces check pane order after reorder/fold, rejection after removal, and a
second hold superseding the first; native menu tests also check actions,
anchor, satellite limits, late answers, reconnects, inactivity and target/server
changes.

| Catalog | States checked |
| --- | --- |
| Settings | Appearance, Terminal, Notifications, Remote hosts, Labs, Developer, About on both forms; Keyboard desktop only |
| Phone | Actions, Switcher, Sessions populated/empty/no-match/loading/unavailable |
| Phone connection | Opening, quiet/slow dial, delayed recovery, unreachable computer, reconnect over retained terminal |
| Terminal recovery | First row visible through disconnect on both forms; offline typing suppressed; one key reaches recovered pane |
| Phone grid | Hold URL copies full link; tap restores keyboard or sends press+release to tracking program |
| Desktop clipboard | Escape keeps clipboard; release copies selection; stale pane rejects paste; pending paste cannot be overtaken; Find edits stay out of terminal |
| ACP answers | Cancelled Submit/Cancel preserve draft on two phone sizes with keyboard shown/hidden; desktop clicks send one matching native answer |
| Desktop overlays | Palette/sessions matches/no-match/resize; context menu; find/long query/miss; toast/error/inbox/news/empty |
| Sheets | Machines and news on both forms; chief, grant, raw relaunch on desktop |
| Palette | Empty/typed/no-match/themes/sessions on both forms; session switch opens phone Sessions |
| Desktop onboarding | Welcome, Look, Agents, Migrate, Machines, Done; Escape from Machines skips Migrate when no agent migrates |
| OpenCode | Desktop lookup/access denial; phone Session row before auth and transcript over injected live lanes; empty search + Enter/tap requests launch in exact session/folder |
| Surface transitions | Close Settings to Galaxy on both forms; cancel partial Sessions pull; focus/dismiss Rename; dismiss extension diagnostics on macOS/Linux |

These samples exercise every `desk::surfaces::Surface` variant on macOS/Linux.
The fast loop samples in-pane states and feature dialogs, not every size,
theme, locale or animation combination. Keep `just rune-motion`, visual review
and platform qualification for timing, pixels, gestures and host behavior.

## Review frames

```sh
just rune-review /absolute/fresh/before
# implement and test, then:
just rune-review /absolute/fresh/after
```

The recipe claims the fresh directory, paints every review frame with the same
run as `just rune-snap` (each `*_visual_review_frames` test through real
`Runtime<Desk>`/GPU exporters), then packages the reviewed families (inbox,
settings, navigation, palette, resources, terminal): PNGs,
element/accessibility trees, `manifest.json`, `index.html` and `judgments.md`.
It refuses an existing output or one inside the Git worktree and fails on any
missing, malformed or mis-sized case. Packager:
`src/test_support/review/`; matrix: `review/inventory.rs` — add a case there and
to the nearest exporter when a flow lacks one. `cargo test` checks every case
names a real exporter; Rust tests beside each exporter assert behavior (focus,
hit bounds, input ownership, drafts).

The `terminal` family is the grid itself (`src/grid/review.rs`): VT torture
screens (box drawing, Powerline seams, blocks/mosaics, underline styles,
scripts/fallback, 256 colours, cursor shapes) in house dark/light and Nord at
1x/2x. `just rune-snap DIR terminal_rendering` paints only it; judge rendering
changes by its before/after frames. Families outside the package (gallery,
onboarding, toast, composer, …) land unpackaged in the same directory (shared
phone notice layout is `toast/`).

## Material checks

Compare `gallery/window-{light,dark}.png` and
`gallery/palette-{light,dark}.png` against the same theme before the change:
distinct pane/selection edges without competing with focus; palette rim against
both panel and dimmed window, especially halfway down the light panel; recessed
search field with raised footer keys; labels on the unshaded part of each face.

In `gallery/phone-terminal-typing.png`, compare narrow modifier keys, letters
and wide space bar; keep caps clear of the scrolling cue. Check forced colours,
increased contrast and reduced transparency without the extra finish. The two
GPU probes in `ui::tokens::finish::tests` check light direction and flat
fallback; compare `terminal/*.png` separately to confirm chrome changes don't
tint the grid.

## Judging

Tests establish behavior and geometry, not an aesthetic score. Look at the
images and say whether the task got easier. Fix real friction, not arbitrary
cosmetics; no new framework, AI dependency or scoring system.

| Category | Questions for before/after judgment |
| --- | --- |
| Alignment and spacing | Related items aligned/grouped with consistent, economical margins? |
| Hierarchy and readability | Next action, names and status clear without decoding icons/chords? |
| Density and responsive layout | Long names, wrapping, scrolling and last row work at small sizes? |
| Navigation and discoverability | Users find actions, orient themselves and leave without losing work? |
| Input and touch ergonomics | Phone targets ≥ 44×44 points, separated, reachable? Input ownership correct? |
| Feedback, empty/error/loading | State and next safe action clear without raw errors or secrets? |
| Motion and perceived responsiveness | Immediate without jumps/stale frames, including reduced motion? |
| Accessibility and contrast | Names, roles, focus and contrast clear in both themes, not colour-only? |

Preserve the command palette, terminal input ownership, literal pane
arrangement, native safe areas and production isolation. Headless frames are
not UIKit, IME, VoiceOver or physical-device proof, and this gallery never
replaces `just rune-check`, packaged or native qualification.
