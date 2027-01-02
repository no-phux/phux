//! The connections: who has one, and when it ends.

use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, oneshot};

use super::{Command, Driver, GOODBYE, wall};
use crate::Error;
use crate::ffi::Refused;
use crate::stream::{End, lock};

/// `CloseReason.IdentityMismatch`.
const IDENTITY_MISMATCH: u8 = 7;

/// The way that is in use.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Path {
    mode: u8,
    pub(crate) rtt: Option<Duration>,
}

impl Path {
    pub(crate) const fn is_direct(self) -> bool {
        // 0 is none and 1 is a relay; the others are IPv4, IPv6 and this network.
        self.mode > 1
    }
}

/// Keeps a connection open for as long as somebody has it.
#[derive(Debug)]
pub(crate) struct Hold {
    pub(super) conn: u64,
    peer: [u8; 32],
    path: Arc<Mutex<Path>>,
    driver: mpsc::UnboundedSender<Command>,
}

impl Hold {
    pub(crate) const fn peer(&self) -> [u8; 32] {
        self.peer
    }
    pub(crate) fn path(&self) -> Path {
        *self.path.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let _ = self.driver.send(Command::Released(self.conn));
    }
}

/// A connection as the driver knows it.
pub(super) struct Conn {
    pub(super) peer: [u8; 32],
    pub(super) dialed: bool,
    pub(super) connected: bool,
    pub(super) hold: Weak<Hold>,
    pub(super) path: Arc<Mutex<Path>>,
    pub(super) waiting: Vec<oneshot::Sender<Result<Arc<Hold>, Error>>>,
    pub(super) unused: Instant,
    /// Nobody here has it any more since then. It ends once the peer has all.
    pub(super) unheld: Option<Instant>,
}

impl Driver {
    pub(super) fn dial(
        &mut self,
        peer: [u8; 32],
        timeout: Duration,
        reply: oneshot::Sender<Result<Arc<Hold>, Error>>,
    ) -> Result<(), Refused> {
        // 0 would be blood-p2p's own timeout.
        let millis = u64::try_from(timeout.as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        let now = self.now();
        let dialed = self
            .core
            .connect(&peer, &self.config.protocol, millis, wall(), now);
        let (id, connected) = match dialed {
            Ok(dialed) => dialed,
            Err(trapped @ Refused::Trapped(_)) => return Err(trapped),
            Err(error) => {
                tracing::debug!(%error, "a dial was refused");
                let _ = reply.send(Err(Error::Unreachable));
                return Ok(());
            }
        };
        let conn = self
            .conns
            .entry(id)
            .or_insert_with(|| Conn::new(peer, true));
        // One that the other side dialed is as good, but now it is held here too.
        conn.dialed = true;
        conn.unheld = None;
        conn.connected |= connected;
        if !conn.connected {
            conn.waiting.push(reply);
        } else if let Some(hold) = held(id, conn, &self.itself) {
            let _ = reply.send(Ok(hold));
        }
        Ok(())
    }

    /// Ends the connections that nobody has, once the peer has all that was
    /// written. blood-p2p's own goodbye does not reach a peer that keeps its side
    /// open: that one takes the next dial for this connection, and the new streams
    /// for old ones. So this ends it in the way that a peer hears of.
    pub(super) fn leave(&mut self) -> Result<(), Refused> {
        let mut ends = Vec::new();
        for (id, conn) in &self.conns {
            let Some(since) = conn.unheld else { continue };
            let busy = self.full.iter().any(|key| key.0 == *id) || self.core.unconfirmed(*id)? > 0;
            if !busy || since.elapsed() > GOODBYE {
                ends.push(*id);
            }
        }
        for id in ends {
            let now = self.now();
            self.core.disconnect(id, now)?;
        }
        Ok(())
    }

    pub(super) fn connected(
        &mut self,
        id: u64,
        peer: [u8; 32],
        mode: u8,
        dialed: bool,
        protocol: &str,
    ) -> Result<(), Refused> {
        if protocol != self.config.protocol {
            let now = self.now();
            return self.core.disconnect(id, now);
        }
        let conn = self
            .conns
            .entry(id)
            .or_insert_with(|| Conn::new(peer, dialed));
        conn.connected = true;
        for reply in std::mem::take(&mut conn.waiting) {
            if let Some(hold) = held(id, conn, &self.itself) {
                let _ = reply.send(Ok(hold));
            }
        }
        self.path(id, mode, None);
        Ok(())
    }

    pub(super) fn disconnected(&mut self, id: u64, reason: u8, timed_out: bool) {
        self.streams.retain(|key, state| {
            if key.0 == id {
                lock(state).ended(End::Lost);
            }
            key.0 != id
        });
        self.full.retain(|key| key.0 != id);
        let Some(conn) = self.conns.remove(&id) else {
            return;
        };
        tracing::debug!(reason, timed_out, "a connection ended");
        let error = if reason == IDENTITY_MISMATCH {
            Error::WrongPeer
        } else {
            Error::Unreachable
        };
        for reply in conn.waiting {
            let _ = reply.send(Err(error.clone()));
        }
    }

    pub(super) fn path(&self, id: u64, mode: u8, rtt_ms: Option<u64>) {
        if let Some(conn) = self.conns.get(&id) {
            let mut path = conn.path.lock().unwrap_or_else(PoisonError::into_inner);
            path.mode = mode;
            path.rtt = rtt_ms.map(Duration::from_millis).or(path.rtt);
        }
    }

    /// Lets go of every connection. Each ends once its peer has all.
    pub(super) fn let_go(&mut self) {
        let now = Instant::now();
        for conn in self.conns.values_mut() {
            conn.unheld.get_or_insert(now);
        }
    }
}

impl Conn {
    pub(super) fn new(peer: [u8; 32], dialed: bool) -> Self {
        Self {
            peer,
            dialed,
            connected: false,
            hold: Weak::new(),
            path: Arc::default(),
            waiting: Vec::new(),
            unused: Instant::now(),
            unheld: None,
        }
    }
}

/// The hold that all users of a connection share.
pub(super) fn held(
    id: u64,
    conn: &mut Conn,
    itself: &mpsc::WeakUnboundedSender<Command>,
) -> Option<Arc<Hold>> {
    if let Some(hold) = conn.hold.upgrade() {
        return Some(hold);
    }
    let hold = Arc::new(Hold {
        conn: id,
        peer: conn.peer,
        path: Arc::clone(&conn.path),
        driver: itself.upgrade()?,
    });
    conn.hold = Arc::downgrade(&hold);
    Some(hold)
}
