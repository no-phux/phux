# phux-web

The phux browser client, compiled to WebAssembly. It renders a live phux
terminal in a `<canvas>` with libghostty-vt (also compiled to wasm) and the
same `phux-protocol` codec the server uses: no JavaScript terminal, no
reimplementation. It is experimental; see [clients](../../docs/clients.md).

## What it glues together

```text
src/vt        ── drives ghostty-vt.wasm (the VT engine)             "render bytes"
phux-protocol ── the exact FrameKind wire codec (shared w/ server)  "the wire"
web-sys       ── WebSocket, <canvas>, KeyboardEvent                 "the browser"
```

`phux-web` connects to a phux server — over WebTransport (HTTP/3 over QUIC,
via `phux server --webtransport`; the browser's QUIC-class transport) when a
session URL is supplied, falling back to a WebSocket after a bounded setup
and protocol HELLO — decodes each frame with `phux-protocol`, feeds the
terminal bytes into the engine, paints the grid (with a blinking cursor), and
sends keystrokes back as `INPUT_KEY` frames. Both transports carry the
identical wire; the WebTransport stream is length-prefixed frames reassembled
by `framing::FrameBuffer`, a WebSocket message is one frame.

After `HELLO_OK` the client picks a session before it attaches. A server
advertising `ORGANIZATION` is asked for its organization page and the client
opens the owner's Intake session; any other server is asked for its state and
the client opens its most recent session. Only a server with no sessions at all
gets a `default` session created.

The `start_webtransport` entry point supervises post-connect transport loss:
each replacement attempt has bounded WT and HELLO setup, then retries through
the authenticated WebSocket fallback after a short delay. Direct `run*` Rust
callers receive a failure-visible `Client` and may reconnect explicitly.

## The VT engine

`src/vt` is a safe Rust driver for ghostty's `libghostty-vt` compiled to
WebAssembly, so truecolor, OSC 8 hyperlinks, Kitty keyboard and grapheme
clustering behave as they do natively. The engine is a self-contained module
that imports nothing and bundles its own allocator. `phux_web_bg.wasm`
embeds the committed `vendor/ghostty-vt.wasm` with `include_bytes!`,
instantiates it at runtime as a second wasm instance, and copies bytes across
the boundary; no Zig is linked into the Rust binary.

```rust
use phux_web::vt::Vt;

let vt = Vt::load().await?;      // instantiate ghostty-vt.wasm
let term = vt.terminal(80, 24);  // a terminal of cols × rows
term.write(b"\x1b[1;32mhello\x1b[0m\n");
let grid = term.grid();          // row-major styled cells plus the cursor
```

A native bootstrap arrives as the server's official GHOSTSNP snapshot.
`Vt::native_snapshot_available()` reports whether the engine decoded a
snapshot through the browser's reader at load; only then does the client offer
`LibghosttySnapshotV1` (codec 5, distinct from pre-1.0 codec 4).
`Vt::native_decoder` stages one unit at a time: feed the READY prefix and call
`ready()` for a renderable `Terminal`, then feed each history page with its
optional Kitty placements, image payload, or FINISH and call
`next_checked(rows)`. A truncated, corrupt, or mismatched unit fails closed
and leaves the READY terminal intact.

The freestanding engine has Kitty graphics disabled: its target has no clock
support. The driver checks every record's CRC and the complete unit's framing
before discarding unsupported image pixels and PAGE placements. Image units
report explicit zero-row progress without calling the engine. Up to two
HISTORY manifests preceding skipped pixels are retained in fixed storage and
delivered with the next PAGE or FINISH. This is snapshot compatibility, not
browser graphics-rendering parity; native clients still decode all pixels.

`tests/fixtures/server-snapshot-v1.bin` is a server capture, regenerated with
`PHUX_BLESS_WEB_FIXTURE=1 cargo nextest run -p phux-terminal browser_snapshot_fixture`.
GHOSTSNP bytes and page splits follow the encoding host's page layout, so that
test compares the decoded terminal, not the bytes; a capture blessed on macOS
or Linux passes on both.

Ordinary client builds reuse the committed engine without Zig; `build.rs`
fails with a clear message if it is missing. To regenerate it from verified
pinned source (the script installs the release-pinned Zig itself):

```sh
bash clients/phux-web/scripts/build-vt-wasm.sh          # → clients/phux-web/vendor/ghostty-vt.wasm
bash clients/phux-web/scripts/build-vt-wasm.sh --check  # byte-for-byte regeneration check
```

The driver uses 1.0's frozen style, grid-reference and selection layouts and
the option-based formatter. `scripts/prepare-vt-wasm.mjs` checks those
layouts, buffer descriptors, enum values and required exports before an
artifact can replace the committed engine.

## Public API

`#[wasm_bindgen]` entry points, designed to be driven from JS:

```js
import init, { start, start_hosted, start_webtransport } from "./pkg/phux_web.js";
await init();
// finds <canvas id="…">, connects, attaches, and runs for the connection's life
await start("wss://host/session", "my-canvas", /*cols*/ 100, /*rows*/ 24);
// or WebTransport-first (phux server --webtransport), WebSocket fallback;
// on a token-authenticated listener append ?token=<hex> to the https URL.
// Fallback carries that token in Sec-WebSocket-Protocol, never the WSS URL:
await start_webtransport("https://host:4433/session", "wss://host/session",
                         "my-canvas", 100, 24);
// hosted live-demo entry returns a controller
const client = await start_hosted(url, "my-canvas", 100, 24, onEvent, signal);
client.split_pane("vertical"); // side-by-side; "horizontal" stacks panes
client.focus_next_pane();
client.close_pane();           // closes the view only; the terminal keeps running
client.kill_pane();            // ends the focused terminal; keeps at least one pane
client.send_key("Escape");     // an on-screen key: named key or one character
client.set_ctrl_latch(true);   // Ctrl for the next typed key; fires phux-modifiers
// client.resize(cols, rows) resizes the view; client.close() releases it
```

Input, touch, scrollback, selection, find, mouse and focus reporting, links,
the bell and title events, and the connection attribute are documented on
the exported `Client` type (`cargo doc` or the `pkg/phux_web.d.ts` wasm-pack
writes).

## Building

Follow [development: browser client](../../docs/development.md#browser-client)
for the tools. The engine module is committed, so ordinary client work needs only the
Rust/WASM tools:

```sh
# build this client to a web package using the committed engine:
cd clients/phux-web && wasm-pack build --target web --release --out-dir pkg
#    → pkg/phux_web.js + pkg/phux_web_bg.wasm  (~2 MB, ~600 KB gzipped;
#      the embedded engine is 1.5 MB of it)
```

Tool versions and installation commands live in the setup guide;
`bun tools/main.ts doctor web` checks them from the repository root.
Changing the engine itself additionally needs Zig; the setup guide documents
verified source acquisition and the byte-for-byte regeneration check.

## Tests

```sh
wasm-pack test --node                 # engine driver, session/codec, input, search, and link routing
# headless Chrome suites against a fresh ws_demo_server, as CI runs them
# (from the repository root):
nix develop .#browser -c bun tools/main.ts web-browser
```

## Design tokens

The client's colours, type and spacing come from the design tokens
(`crates/phux-design/tokens/src`). Nothing in
`src/` or `index.html` spells its own. The canvas paints with `phux-design`
roles. `src/ink.rs` solves them from the pane's palette, or uses the house
look when the program set no palette. The backdrop is the ground, the pane
borders are the strong and muted borders, and search hits use the match
roles. The DOM reads the same roles from `assets/phux-tokens.css` (generated
by `just design-gen`). An embedder that loads no stylesheet falls back to
the house dark values.

Agent badges show a mark, the provider and the status word, all from
`phux_design::tone_of`. An agent whose pane exited nonzero shows as failed.
When the transport is gone, it shows as lost. Entering needs you or failed is
announced once on a polite `#phux-agent-announce` node. The badge list is
not a live region.

The bell washes the canvas at most once a second. If the page prefers
reduced motion, the bell shows an unread dot instead, until the next
input. `src/style_literals_tests.rs` stops raw colour literals and physical
inline properties from coming back.

## Scope

Up to four independent terminal panes on one transport, with text, color, and
cursor rendering. Images (sixel and Kitty graphics, which the engine parses)
are not drawn.

## License

Apache-2.0.

## Hosted pane presentation

`HostedClient` owns one connection and its validated terminal replicas. Keep
that client and its canvas alive when promoting a preview into a workspace;
calling `start_hosted` again opens another connection.

The canvas emits bubbling `CustomEvent`s with generated TypeScript types:

- `phux-panes`: `PaneState`, retaining `count`, `focused`, `pending` and optional
  `error`, with `panes: PaneDescriptor[]` and total cell `cols`/`rows`.
- `phux-render`: `PaneRenderDetail`, emitted after a full real canvas paint.
  It carries the same canonical pane rectangles plus backing-store
  `pixelWidth`/`pixelHeight`. Each rectangle has `id`, `x`, `y`, `cols`, `rows`
  in cells and excludes separators. Optional `cursorRow` is the pane-local
  engine cursor row from the last full paint, reusing grids already read by the
  renderer. Clamp it to the visible rectangle during a pending resize.
  `phux-panes` may omit it before the first paint. The event is dispatched without an App
  borrow, so a listener can call the client. Cursor-only blink redraws do not
  emit this presentation event; no perpetual preview-copy timer is needed.

A preview can crop the painted source canvas using these actual rectangles.
This shares the existing terminal replicas; it does not create shells, expose
raw transport bytes, or add another subscription.

`focus_pane(id)` accepts an exact canonical id from a visible descriptor,
including satellite selectors, and rejects hidden or unready terminals.
`send_text(text)` sends one structured, trusted paste to the focused terminal:
at most 4096 UTF-8 bytes, empty text is a no-op, and no Enter key is appended.
Use `send_key("Enter")` separately when intended. Backend command support and
session admission remain the server's responsibility.

Focused browser regressions are named `presentation_*` and run without a
server fixture.

### Transparent glass appearance

`HostedClient.set_glass_mode(true)` opts one existing client into a transparent
canvas backdrop, no native pane borders, and transparent cells where the
terminal has no explicit background. Opaque rendering remains the default;
`set_glass_mode(false)` restores it. The Rust `render` and
`render_cursor_row` functions take the same choice as a `glass` flag.

Explicit ANSI backgrounds stay opaque even when black or identical to the
terminal's default RGB. Inverse cells, selection/search overlays and cursor
colors remain visible. The VT adapter reads the real cell inverse flag from
the pinned `GhosttyStyle` C ABI. Glass redraws clear the previous row before
painting glyphs or a blinking cursor, so erased text and wide glyphs leave no
trails. No CSS blend mode or color-keying is used.
