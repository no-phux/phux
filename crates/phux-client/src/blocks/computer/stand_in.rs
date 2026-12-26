//! The other end of a [`Computer`] in a test: no network, no server.

use std::sync::Arc;

use phux_client_core::blocks::{HostRead, Read};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::ToClient;

use super::inner::Inner;
use super::{Became, Computer, News, Once, State, Wake, Welcome};

/// What a test does in place of a computer.
#[derive(Debug)]
pub struct StandIn {
    inner: Arc<Inner>,
}

impl Computer {
    /// One that only does what the [`StandIn`] says.
    #[must_use]
    pub fn stand_in(wake: Wake) -> (Self, StandIn) {
        let inner = Arc::new(Inner::new(wake));
        let computer = Self {
            inner: inner.clone(),
        };
        (computer, StandIn { inner })
    }
}

impl StandIn {
    /// It answers.
    pub fn comes(&self, welcome: Welcome) {
        let here = |shared: &mut super::inner::Shared| shared.state = State::Here(welcome);
        self.inner.happened(News::Here, here);
    }

    /// It goes, or was never there.
    pub fn goes(&self, state: State) {
        let away = |shared: &mut super::inner::Shared| shared.state = state;
        self.inner.happened(News::Away, away);
    }

    /// The host's lists were read.
    pub fn host(&self, read: HostRead) {
        self.inner.happened(News::Records, |shared| {
            let _ = shared.records.host.read(read);
        });
    }

    /// A session was read.
    pub fn session(&self, read: Read) {
        self.inner.happened(News::Records, |shared| {
            let session = shared.records.sessions.entry(read.session.key);
            let _ = session.or_default().read(read);
        });
    }

    /// The server says something.
    pub fn says(&self, message: impl Into<ToClient>) {
        let said = News::Said(Box::new(message.into()));
        self.inner.happened(said, |_| {});
    }

    /// Something that was to be done once is over.
    pub fn became(&self, operation: wire::OperationId, how: Became) {
        self.inner.happened(News::Became { operation, how }, |_| {});
    }

    /// Everything that was asked for since the last call: what is to be done
    /// once, and what was said.
    #[must_use]
    pub fn asked(&self) -> (Vec<(wire::OperationId, Once)>, Vec<FromClient>) {
        let asked = self.inner.asked();
        (asked.once, asked.say)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use phux_protocol::v2::client::Act;

    use super::*;

    #[test]
    fn it_wakes_once_until_somebody_looks() {
        let wakes = Arc::new(AtomicU32::new(0));
        let counts = wakes.clone();
        let wake = move || {
            counts.fetch_add(1, Ordering::Relaxed);
        };
        let (computer, there) = Computer::stand_in(Arc::new(wake));
        there.goes(State::Old);
        there.goes(State::Refused("this phone was removed".to_owned()));
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert_eq!(computer.news().len(), 2);
        there.goes(State::Old);
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
        assert_eq!(computer.state(), State::Old);
    }

    #[test]
    fn what_is_typed_while_it_is_away_is_kept_and_what_is_said_is_not() {
        let (computer, there) = Computer::stand_in(Arc::new(|| {}));
        let input = Once::Input {
            block: wire::BlockRef {
                host: wire::HostKey::from_bytes([2; 16]),
                block: wire::BlockKey::from_bytes([4; 16]),
            },
            run: wire::RunId(5),
            act: Act::Typed,
            input: wire::Opaque::new("typed", b"l".to_vec()),
        };
        let operation = computer.once(input);
        let ping = phux_protocol::v2::client::Ping { nonce: 1 };
        assert!(!computer.say(ping));
        let (once, said) = there.asked();
        assert_eq!(once[0].0, operation);
        assert!(said.is_empty());
    }
}
