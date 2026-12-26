//! Keeping the computer awake while something works, as 1.x does.

use phux_config::KeepAwake;

use super::host::Host;
use crate::keep_awake::{Held, Wants};

/// What the person wants, and what came of it.
#[derive(Debug, Default)]
pub(super) struct Awake {
    pub(super) mode: KeepAwake,
    pub(super) held: Option<Held>,
}

impl Wants for Host {
    fn wants(&self) -> (KeepAwake, usize) {
        self.with(|server, _| (server.awake.mode, server.live.working()))
    }

    fn tell(&self, state: Option<Held>) {
        self.with(|server, _| server.awake.held = state);
    }
}
