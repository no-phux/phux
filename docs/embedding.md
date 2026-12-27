---
group: build
order: 7
---

# Embed phux

Show phux blocks in your own Rust program, and draw them your way.

Two crates do the work: `phux-client` keeps the connection and the lists, and
`phux-client-runtime` makes a `draw::DrawList` of a terminal for you to paint.
Depend on them by path or git. The [phone apps](./clients.md#phones) are the
[Rune client](../clients/rune/README.md), which is built on them. See its
[iOS bridge](../clients/rune/ios/bridge) and
[Android library](../clients/rune/android) for native entry points.

```text
Computer::open ─▶ news ─┬▶ records: hosts, sessions, tabs, blocks
                        └▶ Shown (one per terminal) ─▶ Frames ─▶ GridFrame ─▶ DrawList
```

## Any Rust toolkit

A `Computer` is one server that you look at. It never waits, connects again by
itself, and calls `wake` from another thread when there is something new.

```rust
use std::sync::Arc;

use phux_client::blocks::{Computer, News, State, Tries};
use phux_client_core::shown::{Fit, Heard, Of, Shown};
use phux_client_runtime::Target;
use phux_client_runtime::draw::{DrawList, Theme, Visibility};
use phux_client_runtime::publication::Rgb;
use phux_client_runtime::shown::Frames;
use phux_protocol::v2::{BlockRef, Size};

fn connect(socket: std::path::PathBuf, wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<Computer> {
    Computer::open(Target::uds(socket), "my program", Tries::default(), Arc::new(wake))
}

// One terminal on the screen.
struct Pane {
    block: BlockRef,
    shown: Shown,
    frames: Frames,
}

impl Pane {
    // Before each frame: see that its view is open, at this size.
    fn fit(&mut self, computer: &Computer, size: &Size, of: Of) {
        if !matches!(computer.state(), State::Here(_)) {
            return;
        }
        match self.shown.fit(size, of) {
            Fit::Fits => {}
            Fit::Resize(resize) => drop(computer.say(resize)),
            Fit::Open => drop(computer.say(self.shown.open(computer.number(), self.block))),
        }
    }

    // Each of `computer.news()`. Whether there is something to draw.
    fn hear(&mut self, news: &News) -> bool {
        match news {
            News::Said(said) => matches!(self.shown.hear(said), Ok(Heard::Draw)),
            News::Away => {
                self.shown.leave();
                false
            }
            _ => false,
        }
    }

    fn draw(&mut self, theme: &Theme<Rgb>) -> Option<DrawList<Rgb>> {
        let frame = self.frames.draw(self.shown.seen()?).ok()?;
        Some(DrawList::build(&frame, theme, Visibility::default()))
    }
}
```

- `computer.show` says which session is on the screen, and `computer.records` has
  it. `Of::now` reads there which run of the block a view is of.
- Not every block is a terminal. For one that you can't draw,
  `phux_client_core::blocks::card` says what to show in its place.
- Whatever must not be lost and must not happen twice goes through
  `computer.once`: changes, answers and typing. What became of it comes as
  `News::Became`. If that is `Unknown`, tell the person and don't ask again.
- `State::Old` is a server of phux 1.x. This does not speak to it.

`Theme<C>` maps `Rgb` to your colour type. `draw::boxes::pieces` draws box
drawing, shades, Powerline, sextants/octants, braille, and Legacy Computing in
device pixels; `draw::boxes::block` snaps block-cell regions;
`draw::underline::marks` lays out underlines, strikethroughs, and overlines
from `underline::Lines`.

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

Placements arrive in `GridFrame.images`. Filter with `sample_source`, clamped
to the source crop, so placeholders/fractional sizes do not seam or bleed.
Layer by z: below `-1073741824` under non-default cell backgrounds (explicit
background masks it even if equal to default), other negatives under glyphs,
nonnegative above text. Placeholder glyphs do not paint; backgrounds do.
Say how large a cell really is in `Size::cell`. File and shared-memory media are
disabled.

## The Swift and Kotlin library has ended

phux 2.0 has no `PhuxMobileFFI.xcframework` and no Android archive. The ones in
1.x releases speak only the 1.x protocol, so an app built on them can't connect
to a 2.0 server. This does not affect the phux
phone apps, which don't use them.

Before you move to 2.0, build your app in Rust as above, or
[drive phux from a program](./building.md).

## With a 1.x server

This part is for the iPhone app, which still reaches a computer with phux 1.x.
`phux_client_runtime::Runtime` speaks the [1.x protocol](./protocol.md#the-1x-protocol)
and no other. Don't build anything new on it.

### Creation and view lifetime

`ControlPlane::create_session(name, lifetime, launch)` is exact creation: a
colliding name is a host refusal, never implicit attach. `submit_spawn` creates
a terminal in the selected/addressed session without changing selection.
`WorkflowSubmission` is `NotQueued` (no accepted work), `Queued` (exact request
id), or `Journaled` (retained operation id and optional spawn id); none is host
commit or execution. Reconcile `OrganizationOperation` under the original
operation after a lost receipt; `Unknown` never authorizes a new create.
`spawn_terminal_in_directory` requires the existing session and does not
create/select it. Session creation returns journaled operation text;
`Event::OrganizationOperation` carries settlement and the committed key.
Queued spawns settle as `TerminalCreation`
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

### Frames, wakes, and input

One listener and one event drain per client: drain, then invalidate only
affected views. A removed slot clears stale presentation even when its
generation matches the cache. Never present a cached frame as proof of
recovery. Raw-send success means queued, not delivered. Unknown delivery is
terminal-wide: clear it with `acknowledge_projection_if` only after the frame
carrying that fence was presented on a visible, unclipped terminal. Building
or painting is not presenting, and a late receipt must not clear a newer fence
(Rune: `clients/rune/src/desk/frame.rs`).

### Documents, trees, and surfaces

Whole-document [resources](./resource-kinds.md) publish whole into the same
slot table, newest wins. On `Event::DocumentPublished`, read with
`Client::acquire_document_at(resource_id, generation)`; `None` means a newer
wake follows, so no document is copied twice. Show the last one read, not the
highest `seq`. One wake per resource waits undrained and is never dropped by
the queue cap. A slot retires when its resource closes, detaches, is released,
or the server/engine restarts. Without `engine`, documents are dropped.

### Runtime consumer contract

- Do not build another dialer; the driver decodes every frame. Queues and
  publications are bounded.
- `take_observation` drains events and samples status, topology, failure, and
  `connection_epoch` under one lock. The same terminal id after reconnect is
  not the same observation: validate stable identities before attaching and
  spend a lease takeover once, never on every reconnect.
- Geometry comes from server frames; only the size-owning view sends resize.
- `close_terminals` needs a current handshake (and live organization snapshot
  on an organization peer); it returns a request id or `None`,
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
