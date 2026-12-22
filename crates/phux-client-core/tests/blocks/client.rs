//! One client, following what a [`Host`] sends.

use phux_client_core::blocks::{Mirror, Own};
use phux_core::SessionKey;
use phux_core::block::BlockKey;

use crate::host::Host;

/// One client of one session.
pub struct Client {
    pub session: SessionKey,
    pub mirror: Mirror,
    pub own: Own,
    /// How much of what was sent has reached it.
    pub heard: usize,
}

impl Client {
    pub fn new(host: &Host, session: SessionKey) -> Self {
        let mut client = Self {
            session,
            mirror: Mirror::new(),
            own: Own::new(Some(1)),
            heard: host.sent.get(&session).map_or(0, Vec::len),
        };
        client.read(host);
        client
    }

    pub const fn view(&self) -> &phux_client_core::blocks::SessionView {
        self.mirror.view().unwrap()
    }

    pub fn read(&mut self, host: &Host) {
        if let Some(read) = host.read(self.session) {
            let _ = self.mirror.read(read);
            self.settle();
        }
    }

    pub fn settle(&mut self) {
        if let Some(view) = self.mirror.view() {
            self.own.settle(view);
        }
    }

    /// Hear everything that was sent.
    pub fn listen(&mut self, host: &Host) {
        let sent = host.sent.get(&self.session).into_iter().flatten();
        for update in sent.skip(self.heard) {
            self.heard += 1;
            let heard = self.mirror.update(update.clone());
            assert_eq!(
                heard,
                phux_client_core::blocks::Heard::Changed,
                "{update:?}"
            );
            self.settle();
        }
    }

    pub fn focus(&mut self, block: BlockKey) {
        assert!(self.own.focus(self.mirror.view().unwrap(), block));
    }

    pub fn focused(&self) -> Option<BlockKey> {
        self.own.focused(self.view())
    }

    pub fn screen(&self) -> phux_client_core::blocks::Screen {
        self.own.screen(self.view()).unwrap()
    }
}
