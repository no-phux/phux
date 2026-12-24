# Developing the phux app

Use `--phone` to [preview the phone layout](./MOBILE.md) on desktop.
The [iOS app](./ios/README.md) uses UIKit for input and safe areas. CI runs
a live session in the simulator. See [device checks](./MOBILE_GAPS.md#iphone)
for what still needs hardware.

Rune is pinned to one immutable `dev` commit in `Cargo.toml`; this crate has
its own workspace and lock. The [Rune upstream follower](upstream/README.md)
checks for updates. `tests/policy/pins.rs` checks that Rune and OpenCode
agree on the revision. Keep workspace patches out of the build.
When updating the pin, run the upstream Rune tests
`ime_sync_skips_unchanged_cursor_area_and_resends_on_change_reset_or_reentry`
and `ime_sync_skips_unchanged_area_for_app_ime_cursor` in that workspace (Cargo
cannot run nonmember dependency tests from here). They do not replace
`rune-check`, client IME regressions, packaged/native qualification or Linux
real-compositor CI.

Release builds keep `tooling` (packaged qualification and the updater's GPU
launch check render headlessly). Desktop startup calls `rune::orderly_exit()`
so window destruction still closes popup commands and releases server leases.

## Client lifecycle

An attached socket, selected session, leased view and first frame are separate
milestones; a window can show a retained frame while its socket is down. Follow
the transition that stopped:

```text
dial/attach ──▶ select or restore ──▶ open terminal ──▶ first frame ──▶ shown
  link/home        durable session key      view lease       publication
```

| Transition | Owner | Settled by |
| --- | --- | --- |
| Dial, attach, reconnect | `desk/link.rs`, `desk/events.rs` | A runtime observation for this connection; a network change probes transport; replacing the runtime retires its handles. |
| Select or restore a workspace | `desk/home.rs` | Current authority inventory resolves the session and saved resource; a name or pane number alone is not identity. |
| Create a session | `desk/sessions.rs`, `desk/events/receipts.rs` | The operation receipt; a lost reply never authorizes creating again. |
| Open a terminal | `desk/view_intent.rs`, `desk/shown.rs` | First publication for the requested source; a rejected subscription ends it, a fresh selection starts another. |
| Show its first frame | `desk/shown/opening.rs` | A frame, another destination, or a deadline offering **Try again** and **Choose pane…**; a late frame still opens. |
| Suspend or replace a connection | `mobile.rs`, `desk/link/replacement.rs` | Withdraw visible/focused state and connection-specific interactions; keep window-local navigation. |

Recovery tests assert what a retained frame cannot prove: fresh output after
resume, a selection resolving to its durable key, or a rejected request staying
quiet until the next explicit choice.

```sh
# repo root: disposable dev server, never the installed one
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  PHUX_PROFILE=rune-test target/debug/phux --socket /tmp/phux-test/s server --ensure

# client: unset every inherited PHUX_* variable first
cd clients/rune
cargo test
env -u PHUX_SOCKET -u PHUX_TERMINAL_ID -u PHUX_PROFILE \
  cargo run -- --socket /tmp/phux-test/s --session work
```

Headless tooling checks a change without a window:

```sh
cargo run -- --socket /tmp/phux-test/s --snap out.png --at 3 --size 1100x720
cargo run -- --socket /tmp/phux-test/s --script typing.json --snap out.png --at 5
```

On Linux, headless frames still reserve macOS traffic-light space at top left
(upstream `headless_chrome` reports its inset everywhere); a real Linux window
has no gap. `--tree out.json` writes the element tree with the OS
[accessibility](https://github.com/anomalyco/rune/tree/dev/crates/rune#accessibility)
tree under `"accessibility"`. Headless time does not pace phux's server
workers: use `--realtime` against a live server, and wait for the attached
terminal before measuring. Packaged desktop/phone qualification uses wall-clock
pacing. The native resources review test reads back a real Rune GPU frame with
PNG and JSON panes together and checks pixels, image draw commands, JSON text
and **Read-only mirror**; its frame and tree are `resources/mixed.png`/`.json`
among the review frames, with no server involved.

## Keystroke latency

Rune writes hops into the server echo trace (`PHUX_ECHO_HOPS=FILE`, lines
`pid TAB hop TAB unix_nanos TAB thread`):

```text
stdin ──▶ send ──[server hops]─▶ client_recv ──▶ build ──▶ stdout
key      handed to               runtime wakes   new frame  first frame drawn
arrives  runtime                 window          publication (present; headless submit)
```

`PHUX_ECHO_FAST=0` disables the server's fast paths and the echo wait for a
single-binary before/after. A key runs in a presented frame, so an echo landing
later waits for the display's next opportunity. The key's frame holds up to
4 ms for the view's next publication, woken by the runtime publish rather than
polling (`desk/input/echo.rs`), letting a local echo draw in the same frame.
The historical bench driver is
[archived](https://github.com/no-phux/phux/tree/6fdf1590f588619035514a3626febdc7b98a4aef/clients/rune/bench).

On macOS notifications need the signed bundle (`rune_notify::available`);
`cargo run` can't post, and Settings says so. On Linux any build posts with
`notify-send` on `PATH` and withdraws via `gdbus`.

`cargo xtask package VERSION OUT_DIR [APP_DIR]` builds the host release archive
(ad-hoc signed; a local build may link the dev shell's libraries, so ship CI
builds) and needs `bun` for notices. `just rune-check` is the gate and
`just rune-deny` checks the lockfile; both run in CI's `rune` lane, which also
packages and launches with `cargo xtask qualify ARCHIVE PHUX`. A Nix-linked dev
check can fail where CI's rustup build passes. [Releasing](../../docs/releasing.md)
covers tags and bad releases.

| Module | Owns |
| --- | --- |
| `mobile`, `desk/native_input`, `ios/` | native transport, target-bound UIKit editing, Metal host, simulator qualification; desktop `main` delegates to the library |
| `launch`, `updates`, `diag` | CLI discovery and `phux server --ensure`; update feed/staging/swap and phux CLI; logs, panic hook, Copy diagnostics |
| `desk` | preferences, platform services, window composition; `desk/connection` owns one client's workspace, view leases and request namespace |
| `desk/surfaces`, `ui` | one back-to-front surface order for paint, keyboard, paste and native editing; `ui/*`: sidebar, tabs, panes, overlays, inbox, settings, palette |
| `features/changes`, `features/plugins`, `features/opencode`, `features/scenes`, `features/chat` | changes presentation, plugin surfaces, [OpenCode](./OPENCODE.md), [scenes](./SCENES.md), an agent's transcript as a phone chat |
| `desk/fleet`, `galaxy`, `desk/galaxy`, `ui/galaxy`, `playground`, `ui/playground` | fleet projection and navigation, galaxy geometry/state/view, harness colours and its chrome |
| `test_support` | isolated window preferences, configurable embedded clients, snapshots and review packaging |
| `links`, `activity`, `inbox`, `alerts`, `dock`, `features/opened`, `handoff` | OSC 8/URL links; per-terminal agent state and what needs you; waiting work; notifications, clicks, Dock count, [macOS](./MAC.md); `NSUserActivity` handoff |
| `theme`, `palette`, `onboarding`, `grid`, `keys` | shared theme catalog and adapters; palette items and fuzzy rank; first-run steps; cell metrics and Rune grid elements; key atoms and shortcuts |

## Ownership

`Desk` is Rune's single root state, not a second terminal runtime. `Connection`
holds handles, view leases, layout, resource publications and request
correlations for one runtime client; preferences, native trust, window
geometry, update workers and quick-terminal registration stay on the window.

A transport reconnect on the same client keeps replay-safe correlations.
Replacing an ended client retires old views and popup commands before resetting
its namespace. A retry restores terminal focus or a document's stable key and
keeps window-local Settings and drafts; a machine switch also clears
machine-bound confirmations, navigation and activity. Neither rebuilds the
window or reloads preferences. Image-cache admission accounting survives
resource retirement with its cache. Painting and input share the surface order
on desktop and phone; Settings and its theme palette may nest. Clipboard and
native-editing callbacks are fenced to the originating runtime namespace and
incarnation, not a pane number.

Keep feature transitions with the feature, with small `Desk` adapters for
window effects; keep presentation separate from the Rune view. Shared chrome
belongs in `ui`, fixtures in `test_support`.

### Shape

`tests/policy/shape.rs` holds four ratchets that only tighten: `Desk` and
`Connection` gain no field (state lives under `src/features/`, reached through
`Desk::features`), no feature imports a sibling, and shared code names phone
and feature modules no more often (ask the [feature registry](./src/features.rs)).
Lower a ceiling you beat.

## Design tokens

The chrome draws only from `ui::tokens::Tokens`, built from the design tokens
through `phux_design` ([design language](../../docs/design-language.md)).
`Tokens::for_window` derives the chosen or house look in system appearance
(increased contrast and forced colours when asked); `Tokens::for_phone` uses
the terminal ground's mode at the reported text size. Both read reduce
transparency and text size from `Desk`; memos key on `tokens.version`, never a
theme id (Omarchy swaps palettes under one id). `ui/tokens/kit.rs` builds the
kit with an exhaustive literal, so a new kit field breaks the build.

- Colours are roles (`t.roles.layer.raised`, `t.roles.status.needs_you_wash`)
  painted with `Paint::paint`, alpha included. Type is
  `t.ty.{micro,caption,label,body,lead,title,display,mono}`; `t.space`,
  `t.radius`, `t.icon` hold sizes; `t.motion` holds springs.
- `t.elevate(e, Tier::{Raised,Floating,Overlay})` appends CSS front-to-back
  shadows reversed. Resting rows select with fill; floating surfaces get a rim
  and shadow. `t.elevate_panel` drops the shadow ring when a surface draws its
  own rim/outline. Attention keeps its mark and word; focus keeps its ring.
- Status is `t.status.state(phux_design::State::…)` (ink, mark, word), drawn by
  `ui::badge::{mark, tone_badge}`. Own row pieces are `ui::rows` (`lifted`,
  `contrast_cue`, `disclosure`); kit components take `&t.kit`.
- Kit overlays mount above the window via `ui::kit_overlay` (palette/context
  menus, pickers, session menu, previews, OpenCode docks); toasts are
  `Surface::Toasts`.

`cargo test` holds policy (`tests/policy/`): lint table vs root, pins, copy
style, raw-style-literal ratchet (names file, line and replacement token),
motion ownership, and [shape](#shape). `just rune-snap DIR` paints every
`*_visual_review_frames` test through `test_support::snap` under
`DIR/<family>/` (design fixture included), using `RUNE_SNAP_DIR` as the only
variable. `DIR` must be absolute and outside the checkout; a filter matching no
test fails. New review tests take that suffix and use `snap`, never their own
variable/path; without `RUNE_SNAP_DIR` they still build/check frames, writing
nothing.

Idioms the audit literal check allows, with reasons:

- **Hover reveal.** `ui::controls::{under_pointer, until_pointer}` is the one
  `group_opacity` outside owner paths: resting/hover swaps at 0 or 1 without a
  view rebuild (tab chord/close, drag grips, and similar); it never dims.
- **Unfocused split dim.** Non-keyboard panes sit under `layer.scrim`, the
  modal scrim's role at pane scope, as a window behind a sheet.
- **BEL wash: n/a.** The app draws no BEL wash; off-screen bells are the row's
  bell mark and word (`activity::Mark::Bell`).
- **Lost and ended.** Closed terminals leave the tree and a lost link is
  window-wide in the title bar, so rows reach `tone_of`
  (`Activity::tone_input`) without `exit`, `crashed` or `link`.

### Kit deviations

`rune-kit` is adopted where its look fits; otherwise phux keeps its own
component or accepts a listed difference. The gallery's states page paints the
adopted kit controls, so a kit bump is reviewed.

| Area | phux's choice or accepted deviation |
| --- | --- |
| Kit geometry | Radii and fixed heights are literal; `kit.radius` maps `{xs: xs, sm: xs, md: sm, lg: md, xl: lg}`; buttons use `.min_h(grown(...))` to grow with type size. |
| Disabled controls | Kit dims with `layer_opacity`; own disabled controls use faint ink. `Tokens::controls` overrides boundaries and checked-box colours. |
| `cx.web_focus()` | Off: it moves a modal's first focus and focuses controls on press, changing Settings search blur and context-menu walking. Rows and kit controls stay focusable. |
| Tabs, rows, sidebar | Not `TabStrip`, `List` or `Sidebar`: tabs, sidebar (`sidebar-list`, one following focus group) and palette rows are phux's own for keys, menus, identity marks and mixed content. |
| Badge, sheet, toast | `ui::badge` draws mark/word/tone (kit badge cannot take a tone, is live); `ui::Sheet` wraps Rune's `.modal` (kit `Dialog` lacks top offset/footer rule/scrolling body); toasts are own cards inside kit `ToastRegion`. |
| Diff, fields, special controls | Changes diff uses `diff.*`/`syntax.*` roles; fields keep native `text_input` in a kit-`TextInput`-like shell with app keys (`palette-query`, `find-query`, `inbox-reply`, `settings-query`, `machine-field`, `rename-field`, ACP fields); find checkbox and onboarding glass slider are own; switch rows carry switch semantics while the kit `Switch` is `focusable(false)` and hidden. |
