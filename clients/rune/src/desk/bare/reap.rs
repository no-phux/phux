//! Bare sessions this app made, on record until they are seen gone, so one
//! it could not end (a quit, a crash, a lost connection) is ended the next
//! time the app connects.
//!
//! A session is told apart by the key its create was answered with, not by
//! its name or what runs in it: a client cannot read another session's
//! command, and any session may be called `tui`. A recorded key that is
//! still listed, still ephemeral, and in no window of this app is a
//! leftover.

use std::sync::Mutex;

use phux_client_runtime::Client;
use phux_client_runtime::control::Topology;
use phux_protocol::ids::SessionKey;
use phux_protocol::wire::frame::SessionLifetime;

use crate::desk::Desk;

/// Where the records are saved.
const PREF: &str = "bare_sessions";
/// The most records kept: older ones belong to servers not seen since.
const KEPT: usize = 16;

/// One session this app made for a bare window.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Made {
    /// The authority that keyed it, as text; empty when it was not known.
    pub authority: String,
    pub session: SessionKey,
}

/// The sessions some window of this app is in right now: never leftovers,
/// whichever window connects.
static HELD: Mutex<Vec<SessionKey>> = Mutex::new(Vec::new());

fn hold(key: SessionKey) {
    if let Ok(mut held) = HELD.lock()
        && !held.contains(&key)
    {
        held.push(key);
    }
}

/// `key`'s window is out of it.
pub(super) fn release(key: SessionKey) {
    if let Ok(mut held) = HELD.lock() {
        held.retain(|held| *held != key);
    }
}

fn held(key: &SessionKey) -> bool {
    HELD.lock().is_ok_and(|held| held.contains(key))
}

/// The recorded sessions to end on `topology`'s server, and the records to
/// keep. A record of this server's authority whose session is gone, or is
/// no longer one that ends with its last pane, is dropped; one of another
/// authority, or in a window now, is kept untouched.
pub(super) fn sweep(
    made: &[Made],
    topology: &Topology,
    held: impl Fn(&SessionKey) -> bool,
) -> (Vec<SessionKey>, Vec<Made>) {
    let authority = topology.authority.map(|authority| authority.to_string());
    let (mut end, mut keep) = (Vec::new(), Vec::new());
    for record in made {
        let key = record.session;
        if held(&key) {
            keep.push(record.clone());
            continue;
        }
        let session = topology.session_keyed(&key);
        let here = Some(&record.authority) == authority.as_ref();
        match session {
            Some(session) if session.lifetime == Some(SessionLifetime::Ephemeral) => {
                end.push(key);
                keep.push(record.clone());
            }
            Some(_) => {}
            None if here => {}
            None => keep.push(record.clone()),
        }
    }
    (end, keep)
}

impl Desk {
    /// Put the session `key` on record as this window's.
    pub(super) fn claim_bare(&mut self, key: SessionKey) {
        hold(key);
        let authority = (self.connection.topology.as_ref())
            .and_then(|topology| topology.authority)
            .map_or_else(String::new, |authority| authority.to_string());
        let record = Made {
            authority,
            session: key,
        };
        let _ = self.prefs.update::<Vec<Made>>(PREF, |made| {
            made.retain(|known| known.session != record.session);
            made.push(record);
            let over = made.len().saturating_sub(KEPT);
            made.drain(..over);
        });
    }

    /// The session `key` was seen gone: nothing is left to end.
    pub(super) fn forget_bare_made(&mut self, key: SessionKey) {
        let _ = self.prefs.update::<Vec<Made>>(PREF, |made| {
            made.retain(|known| known.session != key);
        });
    }

    /// Once per connection, when its topology is keyed: end the sessions
    /// this app made earlier and never ended. A nested terminal UI left
    /// attached would go on sizing the session it attached.
    pub(super) fn reap_bare(&mut self, client: &Client) {
        let epoch = self.connection.view_epoch;
        if self.features.scenes.bare.reaped == Some(epoch) {
            return;
        }
        let Some(topology) = (self.connection.topology.as_ref()).filter(|t| t.authority.is_some())
        else {
            return;
        };
        self.features.scenes.bare.reaped = Some(epoch);
        // Another window may have made one since this one read the file.
        self.prefs.reread();
        let made: Vec<Made> = crate::prefs_value::get(&self.prefs, PREF).unwrap_or_default();
        if made.is_empty() {
            return;
        }
        let (end, keep) = sweep(&made, topology, held);
        for key in end {
            let _ = client.with_control(|control| control.kill_session(key));
        }
        if keep != made {
            let _ = self.prefs.set(PREF, &keep);
        }
    }
}
