# phux-web

This experimental [browser client](../../docs/clients.md#browser) renders
a phux session on a canvas using libghostty-vt compiled to WebAssembly.

## How it works

```text
server ── WebSocket → phux-protocol → libghostty-vt → canvas
   ↑                                                    │
   └────────── input, paste, mouse and resize ──────────┘
```

Each WebSocket message carries one frame. For token-authenticated `wss://`,
send the hex bearer in `Sec-WebSocket-Protocol`. Keep it out of the URL.

After `HELLO_OK` the client picks a session before attaching. A server
advertising `ORGANIZATION` is asked for its organization page and opens the
owner's Intake session when it is live and non-empty; empty/unreadable Intake
falls through to the most recent session. Other servers are asked for state and
open their most recent session. Only a server with no sessions gets a `default`
session created. `run_session` (and the page's `?session=NAME`, or a session
key) attaches that session instead; if the server has none by that name the
page says so, creates nothing and stops redialing.

The **Sessions** button above the terminal (or Ctrl+a s) lists the server's
sessions. Picking one switches on the same connection: `DETACH`, then `ATTACH`
by id once `DETACHED` arrives. If the server refuses it (the session is gone),
the page goes back to the one it left and says so. Once attached, the page
writes the session into the address bar as `?session=` (`phux-session` event),
so a reload or a copied URL opens it, and redials ask for it by key; one gone by
then falls back to Intake or the most recent session (only a `?session=` from
the URL stops the page). A share link sees only its session and gets no picker.

`start_authenticated` supervises post-connect transport loss: bounded
setup/HELLO per attempt, then retry with the same bearer, backing off from
0.5 s to 15 s with jitter; going `online` or back to a visible tab redials at
once. A protocol-major refusal, a revoked or expired link, or a missing
`?session=` stops redialing, marks the canvas `incompatible` and says why
beside it. `enable_auto_reconnect` returns a `LiveClient` whose `resize`
reaches whichever client is serving.

The standalone page (`index.html`) fits the grid to the window and shows
"Reconnecting…" while the canvas is `disconnected`. Besides `?ws=`,
`?token=` and `?session=`, it opens `phux pair` links (`?url=…#token=…`) and scrubs the token
fragment from history.
Direct `run*` Rust callers get a failure-visible `Client` and may reconnect
explicitly.

## The VT engine

`src/vt` is a safe Rust driver for ghostty's `libghostty-vt` compiled to
WebAssembly: truecolor, OSC 8 hyperlinks, Kitty keyboard and grapheme
clustering behave as native. The engine imports nothing and bundles its own
allocator. `phux_web_bg.wasm` embeds committed `vendor/ghostty-vt.wasm` with
`include_bytes!`, instantiates it at runtime as a second wasm instance and
copies bytes across; no Zig links into the Rust binary.

```rust
use phux_web::vt::Vt;

let vt = Vt::load().await?;      // instantiate ghostty-vt.wasm
let term = vt.terminal(80, 24);  // cols × rows
term.write(b"\x1b[1;32mhello\x1b[0m\n");
let grid = term.grid();          // row-major styled cells plus cursor
```

A native bootstrap arrives as the server's official GHOSTSNP snapshot.
`Vt::native_snapshot_available()` reports whether the browser reader decoded a
snapshot at load; only then does the client offer `LibghosttySnapshotV1` (codec
5, distinct from pre-1.0 codec 4). `Vt::native_decoder` stages one unit at a
time: `feed` the READY prefix, `ready()` for a renderable `Terminal`, then feed
each history page (with optional Kitty placements/image payload, or FINISH) and
call `next_checked(rows)`. Truncated, corrupt or mismatched units fail closed,
leaving the READY terminal intact.

The freestanding engine disables Kitty graphics (its target has no clock).
The driver checks every record's CRC and complete unit framing before skipping
unsupported image pixels/PAGE placements; image units report explicit zero-row
progress without calling the engine. Up to two HISTORY manifests preceding
skipped pixels are retained in fixed storage and delivered with the next PAGE
or FINISH. This is snapshot compatibility, not browser graphics parity;
native clients still decode all pixels.

`tests/fixtures/server-snapshot-v1.bin` is a server capture, regenerated with
`PHUX_BLESS_WEB_FIXTURE=1 cargo nextest run -p phux-terminal browser_snapshot_fixture`.
GHOSTSNP bytes and page splits follow the host's page layout, so the test
compares the decoded terminal, not bytes; a capture blessed on macOS or Linux
passes on both.

Ordinary builds reuse the committed engine without Zig; `build.rs` fails
clearly if missing. Regenerate from verified pinned source (the script installs
release-pinned Zig):

```sh
bash clients/phux-web/scripts/build-vt-wasm.sh          # → clients/phux-web/vendor/ghostty-vt.wasm
bash clients/phux-web/scripts/build-vt-wasm.sh --check  # byte-for-byte regeneration check
```

The driver uses 1.0's frozen style, grid-reference and selection layouts and
option-based formatter. `scripts/prepare-vt-wasm.mjs` checks layouts, buffer
descriptors, enum values and required exports before an artifact can replace
the committed engine.

## Public API

`#[wasm_bindgen]` entry points for JS:

```js
import init, { start, start_hosted, start_authenticated } from "./pkg/phux_web.js";
await init();
// finds <canvas id="…">, connects, attaches, runs for the connection's life
await start("wss://host/session", "my-canvas", /*cols*/ 100, /*rows*/ 24);
// token listener: hex bearer rides Sec-WebSocket-Protocol, never URL; redials reuse it
await start_authenticated("wss://host/session", token, "my-canvas", 100, 24);
// hosted live-demo entry returns a controller
const client = await start_hosted(url, "my-canvas", 100, 24, onEvent, signal);
client.split_pane("vertical"); // side-by-side; "horizontal" stacks panes
client.focus_next_pane();
client.close_pane();           // closes view only; terminal keeps running
client.kill_pane();            // ends focused terminal; keeps at least one pane
client.send_key("Escape");     // named key or one character
client.set_ctrl_latch(true);   // Ctrl for next typed key; fires phux-modifiers
// client.resize(cols, rows) resizes; client.close() releases it
```

Input, touch, scrollback, selection, find, mouse/focus reporting, links, bell
and title events, `submit_paste`, and connection attributes are documented on
exported `Client`/`HostedClient` types (`cargo doc` or `pkg/phux_web.d.ts`).

## Building

Follow [development: browser client](../../docs/development.md#browser-client)
for tools. The engine module is committed, so ordinary work needs only
Rust/WASM tools:

```sh
# build to a web package using the committed engine:
cd clients/phux-web && wasm-pack build --target web --release --out-dir pkg
#    → pkg/phux_web.js + pkg/phux_web_bg.wasm
```

`bun tools/main.ts doctor web` checks tool versions from the repository root.
Changing the engine additionally needs Zig; the setup guide covers verified
source acquisition and regeneration.

## Tests

```sh
wasm-pack test --node                 # engine driver, session/codec, input, search, link routing
node --test clients/phux-web/scripts/test-vt-wasm.mjs
# headless Chrome suites against a fresh ws_demo_server, as CI runs them:
nix develop .#browser -c bun tools/main.ts web-browser
```

`just web-check` runs both CI halves: engine ABI/smoke tests and wasm-pack Node
suites, release package, and Chrome suites.

## Design tokens

Colours, type and spacing come from design tokens
(`crates/phux-design/tokens/src`); nothing in `src/` or `index.html` spells its
own. The canvas paints with `phux-design` roles. `src/ink.rs` solves them from
the pane palette, or the house look when no palette is set: backdrop is ground,
pane borders are strong/muted, search hits use match roles. DOM reads the same
roles from `assets/phux-tokens.css` (generated by `just design-gen`); an
embedder without a stylesheet falls back to house dark.

Agent badges show mark, provider and status word from `phux_design::tone_of`;
an exited-nonzero pane is failed, lost transport is lost. Entering needs-you or
failed announces once on polite `#phux-agent-announce`; the badge list is not a
live region. The bell washes the canvas at most once a second; with reduced
motion it shows an unread dot until next input. `src/style_literals_tests.rs`
stops raw colour literals and physical inline properties returning.

## Scope

Up to four independent terminal panes on one transport, with text, colour and
cursor rendering. Images (sixel and Kitty graphics, parsed by the engine) are
not drawn.

## License

Apache-2.0.

## Hosted pane presentation

`HostedClient` owns one connection and its validated terminal replicas. Keep it
and its canvas alive when promoting a preview to a workspace; calling
`start_hosted` again opens another connection.

The canvas emits bubbling `CustomEvent`s with generated TypeScript types:

- `phux-panes`: `PaneState` retaining `count`, `focused`, `pending`, optional
  `error`, `panes: PaneDescriptor[]`, total cell `cols`/`rows`.
- `phux-render`: `PaneRenderDetail` after a full real canvas paint: same
  canonical pane rectangles plus backing `pixelWidth`/`pixelHeight`. Each
  rectangle has `id`, `x`, `y`, `cols`, `rows` in cells excluding separators;
  optional `cursorRow` is the pane-local engine cursor row from the last full
  paint (paste in, clamp during pending resize; `phux-panes` may omit it before
  first paint). Dispatched without an App borrow so listeners can call the
  client. Cursor-only blink redraws don't emit it; no perpetual preview-copy
  timer.

A preview can crop the painted source canvas using these actual rectangles,
sharing the existing replicas: no new shells, raw transport bytes or
subscription.

`focus_pane(id)` accepts an exact canonical visible descriptor id (including
satellite selectors) and rejects hidden/unready terminals. `send_text(text)`
sends one structured trusted paste to the focused terminal: ≤ 4096 UTF-8 bytes,
empty is a no-op, no Enter appended (`send_key("Enter")` separately). Backend
commands and session admission remain the server's job. Focused browser
regressions are named `presentation_*` and run without a server fixture.

### Transparent glass appearance

`HostedClient.set_glass_mode(true)` opts one existing client into a transparent
canvas backdrop, no native pane borders, and transparent cells where the
terminal has no explicit background; opaque is default and
`set_glass_mode(false)` restores it. Rust `render`/`render_cursor_row` take
`glass` too.

Explicit ANSI backgrounds stay opaque even when black or equal to default RGB;
inverse cells, selection/search overlays and cursor colors stay visible. The VT
adapter reads the real cell inverse flag from the pinned `GhosttyStyle` C ABI.
Glass redraws clear the previous row before painting glyphs/cursor, leaving no
trails. No CSS blend mode or color-keying.
