---
group: build
order: 7
---

# Embed phux

Show phux blocks in your own Rust program, and draw them your way.

Two crates do the work: `phux-client` keeps the connection and the lists, and
`phux-client-core` keeps each terminal's picture for you to paint. Depend on
them by path or git.

```text
Computer::open ─▶ news ─┬▶ records: hosts, sessions, tabs, blocks
                        └▶ Shown (one per terminal) ─▶ Picture ─▶ your renderer
```

## Any Rust toolkit

A `Computer` is one server that you look at. It never waits, connects again by
itself, and calls `wake` from another thread when there is something new.

```rust
use std::sync::Arc;

use phux_client::blocks::{Computer, News, State, Tries};
use phux_client_core::shown::{Fit, Heard, Of, Shown};
use phux_client_runtime::Target;
use phux_protocol::v2::{BlockRef, Size};

fn connect(socket: std::path::PathBuf, wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<Computer> {
    Computer::open(Target::uds(socket), "my program", Tries::default(), Arc::new(wake))
}

// One terminal on the screen.
struct Pane {
    block: BlockRef,
    shown: Shown,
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

    // What to paint: libghostty's terminal, as it is now.
    fn terminal(&self) -> Option<&libghostty_vt::Terminal<'static>> {
        Some(self.shown.seen()?.terminal())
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

Paint a terminal with libghostty's own render state, which says what changed
since the last frame. [`phux film`](../crates/phux/src/commands/verbs/film.rs)
is a whole client this way, from the connection to the picture.

Build needs `LIBGHOSTTY_VT_SYS_OPTIMIZE = "ReleaseFast"` under `[env]` in
`.cargo/config.toml` (the only prebuilt archive mode), or Zig on `PATH`.

## The Swift and Kotlin library has ended

phux 2.0 has no `PhuxMobileFFI.xcframework` and no Android archive. The ones in
1.x releases speak only the 1.x protocol, so an app built on them can't connect
to a 2.0 server. This does not affect the phux
phone apps, which don't use them.

Before you move to 2.0, build your app in Rust as above, or
[drive phux from a program](./building.md).
