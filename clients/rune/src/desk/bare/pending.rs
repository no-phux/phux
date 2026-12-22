//! Creates the window submitted and has not seen answered, on record until
//! their sessions are seen gone.
//!
//! A session being made has no key yet, so nothing can end it by key. If
//! its answer never reaches this window (the window closed, the connection
//! was replaced, the receipt was lost) the session would stay, attached to
//! the session the window showed. The create is put on record when it is
//! submitted, with the name it asked for: once it is too old to be any
//! window's, an ephemeral session of that name on that server, which no
//! window has on record by key, is the one it made, and is ended.

use phux_client_runtime::control::Topology;
use phux_protocol::ids::{OperationId, SessionKey};
use phux_protocol::wire::frame::SessionLifetime;

use super::reap::Made;
use crate::desk::Desk;

/// Where the records are saved.
pub(super) const PREF: &str = "bare_creates";
/// The most records kept: older ones belong to servers not seen since.
const KEPT: usize = 16;
/// Seconds after which a create is no window's to wait for: longer than
/// any window waits (`CREATE_MAX`).
pub(super) const SETTLED: u32 = 10;

/// One create submitted for a bare window.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Pending {
    /// The authority it was sent to, as text; empty when it was not known.
    pub authority: String,
    /// The name it asked for, which no session had then.
    pub name: String,
    pub operation: [u8; 16],
    /// When it was submitted, in seconds since the epoch.
    pub at: u64,
}

/// Seconds since the epoch, as the records' clock.
pub(super) fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::SystemTime::UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

/// How old a record may be, in seconds, and still end a session.
const STALE: u64 = 600;

/// What a sweep of the pending creates found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Swept {
    /// Sessions to end.
    pub end: Vec<SessionKey>,
    pub keep: Vec<Pending>,
    /// A record is too young to judge: look again later.
    pub young: bool,
}

/// The sessions unanswered creates left on `topology`'s server, and the
/// records to keep. A young record, or one of another authority, is kept
/// untouched. One whose session is gone, is no longer ephemeral, or is on
/// record by key in `made` (where `reap::sweep` judges it) is dropped.
pub(super) fn sweep(pending: &[Pending], made: &[Made], topology: &Topology, now: u64) -> Swept {
    let authority = topology.authority.map(|authority| authority.to_string());
    let mut swept = Swept::default();
    for record in pending {
        let age = now.saturating_sub(record.at);
        if age >= STALE {
            // Too old to tell its session from another install's of the
            // same name: an ephemeral session ends with its own client.
            continue;
        }
        if age < u64::from(SETTLED) {
            swept.young = true;
            swept.keep.push(record.clone());
            continue;
        }
        if Some(&record.authority) != authority.as_ref() {
            swept.keep.push(record.clone());
            continue;
        }
        let left = (topology.session_named(&record.name))
            .filter(|session| session.lifetime == Some(SessionLifetime::Ephemeral))
            .and_then(|session| session.key)
            .filter(|key| !made.iter().any(|known| known.session == *key));
        if let Some(key) = left {
            swept.end.push(key);
            swept.keep.push(record.clone());
        }
    }
    swept
}

impl Desk {
    /// Put the create `operation` of a session called `name` on record.
    pub(super) fn note_bare_create(&mut self, name: &str, operation: OperationId) {
        let record = Pending {
            authority: self.bare_authority(),
            name: name.to_owned(),
            operation: *operation.as_bytes(),
            at: now(),
        };
        let _ = self.prefs.update::<Vec<Pending>>(PREF, |pending| {
            // The name was free: an older create of it made nothing.
            pending
                .retain(|known| known.authority != record.authority || known.name != record.name);
            pending.push(record);
            let over = pending.len().saturating_sub(KEPT);
            pending.drain(..over);
        });
    }

    /// The create `operation` was answered: its session has a key, or
    /// there is none.
    pub(super) fn forget_bare_create(&mut self, operation: OperationId) {
        let _ = self.prefs.update::<Vec<Pending>>(PREF, |pending| {
            pending.retain(|known| known.operation != *operation.as_bytes());
        });
    }

    /// A create went unanswered: its session, if one was made, is looked
    /// for once the create is too old to be answered.
    pub(super) fn bare_create_unanswered(&mut self) {
        self.features.scenes.bare.reap_at = Some(self.clock + f64::from(SETTLED));
    }
}
