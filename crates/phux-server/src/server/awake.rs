//! Keeping the computer awake while something works, as 1.x does.

use phux_config::KeepAwake;

use super::host::Host;
use crate::keep_awake::{Held, Wants};

/// What the person wants, and what came of it.
#[derive(Debug, Default)]
pub(super) struct Awake {
    /// What a client chose instead of what the configuration says.
    pub(super) asked: Option<KeepAwake>,
    pub(super) held: Option<Held>,
}

impl Wants for Host {
    fn wants(&self) -> (KeepAwake, usize) {
        self.with(|server, _| {
            let awake = &server.awake;
            (
                awake.asked.unwrap_or_else(|| server.settings.now().awake),
                server.live.working(),
            )
        })
    }

    fn tell(&self, state: Option<Held>) {
        self.with(|server, _| server.awake.held = state);
    }
}
