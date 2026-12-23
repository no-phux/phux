---
group: build
order: 7
---

# Embed phux

`phux-client-runtime` runs the libghostty replica in your process and returns
a `draw::DrawList` to paint.

The [desktop app](../clients/rune/README.md) and [phone apps](./clients.md#phones)
share the Rune client. See the [iOS bridge](../clients/rune/ios/bridge)
and [Android library](../clients/rune/android) for native entry points.
Depend on these crates by path or git.

```text
Runtime::connect ─▶ HELLO_OK ─▶ ATTACH/bootstrap ─▶ engine replicas
                                                       │
ViewSource ─▶ create_view ─▶ view id ─▶ acquire_view ─▶ GridFrame ─▶ DrawList
Event wake ─▶ drain/invalidate ─▶ acquire changed views/documents
```

## The Swift and Kotlin library is ending

phux 2.0 has no `PhuxMobileFFI.xcframework` and no Android archive. The last 1.x
release is the last one with them, and they speak only the 1.x protocol, so an
app built on them can't connect to a 2.0 server. This does not affect the phux
phone apps, which don't use them.

Before you move to 2.0, build your app on `phux-client-runtime` from Rust, as
below, or [drive phux from a program](./building.md).

## Any Rust toolkit

The `engine` feature is on by default. `options.control.attach` selects the
session (`None` browses topology). Keep the client and view alive between
callbacks.

```rust
use phux_client_runtime::draw::{DrawList, Theme, Visibility};
use phux_client_runtime::engine::{EngineError, ViewSource};
use phux_protocol::ids::ResourceId;
use phux_client_runtime::publication::Rgb;
use phux_client_runtime::runtime::RuntimeError;
use phux_client_runtime::{Client, ClientOptions, Runtime, Target, ViewId};

fn connect(socket: std::path::PathBuf, options: ClientOptions) -> Result<Client, RuntimeError> {
    Runtime::connect(Target::uds(socket), options)
}

// Capture with the original server identity and connection epoch.
fn source_for_intent(
    client: &Client,
    terminal: &ResourceId,
    observed_server: Option<&[u8]>,
    observed_connection_epoch: u64,
) -> Result<ViewSource, EngineError> {
    client.view_source(terminal, observed_server, observed_connection_epoch)
}
// Retain source through deferred admission: client.create_view(&source)?.
// Invalidate/draw:
fn draw(client: &Client, view: ViewId, theme: &Theme<Rgb>) -> Option<DrawList<Rgb>> {
    let frame = client.acquire_view(view)?;
    Some(DrawList::build(&frame, theme, Visibility::default()))
}
// Close: client.destroy_view(view)?.
```

`Theme<C>` maps `Rgb` to your colour type. `draw::boxes::pieces` draws box
drawing, shades, Powerline, sextants/octants, braille, and Legacy Computing in
device pixels; `draw::boxes::block` snaps block-cell regions;
`draw::underline::marks` lays out underlines, strikethroughs, and overlines
from `underline::Lines`. Send input through `Client::with_control` as Rune's
`desk/input.rs` does; resize from the size-owning view.

### Creation and view lifetime

`ControlPlane::create_session(name, lifetime, launch)` is exact creation: a
colliding name is a host refusal, never implicit attach. `submit_spawn` creates
a terminal in the selected/addressed session without changing selection.
`WorkflowSubmission` is `NotQueued` (no accepted work), `Queued` (exact request
id), or `Journaled` (retained operation id and optional spawn id); none is host
commit or execution. Reconcile `OrganizationOperation` under the original
operation after a lost receipt; `Unknown` never authorizes a new create. UniFFI
spawn methods return `WireWorkflowSubmission`, not zero/void.
`spawn_terminal_in_directory` requires the existing session and does not
create/select it. Session creation returns journaled operation text;
`WireEvent::OrganizationOperation` carries settlement and the committed key.
Queued spawns settle as `TerminalCreation`/`WireTerminalCreationOutcome`
(`LiveTarget`, `Refused`, `Unknown`); `TerminalSpawned` is only a compatibility
projection—never infer refusal from its text.

`ensure_session(name, lifetime, launch)` resolves existing vs created in one
host operation; exact key and `ensured_created` arrive on the retained receipt.
A peer without `SESSION_ENSURE` is explicitly unsupported, with no local race
or uncorrelated attach fallback; ensuring an existing session launches nothing
and changes no selection. Runtime `ControlOptions.attach`/`attach_session` are
lookup-only; wire `CreateIfMissing` is only a transport compatibility edge.
Submit ensure explicitly, then select the receipt's durable key. After server
restart, recovery waits for a new organization seed and same authority/key; a
reused name or numeric id is not a substitute.

Selecting a view is local presentation, not create/attach/terminate.
`destroy_view` releases only that view; siblings and durable execution remain.
Release subscription interest separately when its last consumer leaves.
`view_source` binds the original observed server id and connection epoch to a
renderable slot and exact stream/bootstrap generation. Retain `ViewSource`
through delayed callbacks; `create_view(&source)` validates it on the engine
owner at admission. Stale is `StaleViewSource`, not permission to look up a
newer execution by id; unavailable replica is `ProjectionUnavailable` with no
installed view. A retained offline source works without a socket; `None` as
expected server is valid only for an owner with no negotiated HELLO.
`close_terminals` is execution termination, not view-close: failed creation
gains no implicit cleanup kill; compensation must fence the exact activation.

Build needs `LIBGHOSTTY_VT_SYS_OPTIMIZE = "ReleaseFast"` under `[env]` in
`.cargo/config.toml` (the only prebuilt archive mode), or Zig on `PATH`.

## The draw list

Positions are cells; you choose cell size. Paint in order: fill grid with
`background`; background runs; solid cursor cells; text runs (one character
per column from `col`); block cells (eighths of a cell); decorations across
`start..end`; any other cursor shape. Faint items paint at half alpha.
Colours are final: theme, inverse, selection, and hidden/blinked-off text are
already applied.

## Inline images

Image protocols default to none; advertise only what you paint:

```rust
options.control.image_protocols = phux_protocol::caps::ImageProtocolSet::with(&[
    phux_protocol::caps::ImageProtocol::KittyGraphics,
]);
```

Placements arrive in `GridFrame.images`. Filter with `sample_source`, clamped
to the source crop, so placeholders/fractional sizes do not seam or bleed.
Layer by z: below `-1073741824` under non-default cell backgrounds (explicit
background masks it even if equal to default), other negatives under glyphs,
nonnegative above text. Placeholder glyphs do not paint; backgrounds do.
Report real cell pixels with `ControlPlane::resize_terminal_with_cell`. File
and shared-memory media are disabled.

## Frames, wakes, and input

One listener and one event drain per client: drain, then invalidate only
affected views. A removed slot clears stale presentation even when its
generation matches the cache. Never present a cached frame as proof of
recovery. Raw-send success means queued, not delivered. Unknown delivery is
terminal-wide: clear it with `acknowledge_projection_if` only after the frame
carrying that fence was presented on a visible, unclipped terminal. Building
or painting is not presenting, and a late receipt must not clear a newer fence
(Rune: `clients/rune/src/desk/frame.rs`).

## Documents, trees, and surfaces

Whole-document [resources](./resource-kinds.md) publish whole into the same
slot table, newest wins. On `Event::DocumentPublished`, read with
`Client::acquire_document_at(resource_id, generation)`; `None` means a newer
wake follows, so no document is copied twice. Show the last one read, not the
highest `seq`. One wake per resource waits undrained and is never dropped by
the queue cap. A slot retires when its resource closes, detaches, is released,
or the server/engine restarts. Without `engine`, documents are dropped. UniFFI
`WireEvent::DocumentPublished` carries a `control` class (`page`, `window`,
`display`); `send_document_input(resource_id, intent)` returns a request id
settled by `WireEvent::DocumentInputResult`, or `0` if unsent.

## Runtime consumer contract

- Do not build another dialer; the driver decodes every frame. Queues and
  publications are bounded.
- `take_observation` drains events and samples status, topology, failure, and
  `connection_epoch` under one lock. The same terminal id after reconnect is
  not the same observation: validate stable identities before attaching and
  spend a lease takeover once, never on every reconnect.
- Geometry comes from server frames; only the size-owning view sends resize.
- `close_terminals` needs a current handshake (and live organization snapshot
  on an organization peer); it returns a request id or `None` (`0` in UniFFI),
  settled by `TerminalsClosed` (possibly partially). Watch pane lifecycle for
  closure ([close intents](./organization.md#close-intents)).
- The listener is a coalesced wake on the runtime thread, or synchronously on
  the caller of `set_listener`/`wake`/`close`, outside runtime locks but maybe
  inside yours. Make its context thread-safe, post to UI, never block or
  re-enter the client; `with_control` is non-reentrant.
- Dropping the last `Client` retires callbacks, waits out running ones, joins
  the driver; free callback context after that.
- Agent records are a log, not slots: `Event::AgentPublication` in order. An
  undrained publication replays once after reconnect unless a newer full cut
  supersedes it; accepting is not a presentation receipt.

[`runtime.rs`](../crates/phux-client-runtime/src/runtime.rs),
[`agent_delivery.rs`](../crates/phux-client-runtime/src/control/agent_delivery.rs),
and the [observation](../crates/phux-client-runtime/tests/it/control_plane/observation.rs)
and [recovery](../crates/phux-client-runtime/tests/it/control_plane/recovery.rs)
tests own these contracts. Tolerate new enum members.
