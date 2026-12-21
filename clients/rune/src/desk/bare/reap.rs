//! Bare sessions this app made, on record until they are seen gone, so one
//! it could not end (a quit, a crash, a lost connection) is ended the next
//! time the app connects.
//!
//! A session is told apart by the key its create was answered with, not by
//! its name or what runs in it: a client cannot read another session's
//! command, and any session may be called `tui`. A recorded key that is
//! still listed, still ephemeral, and in no window of any running app is a
//! leftover: a record names the process that made it (`owner`), and one
//! whose process still runs is that process's to end.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use phux_client_runtime::Client;
use phux_client_runtime::control::Topology;
use phux_protocol::ids::SessionKey;
use phux_protocol::wire::frame::SessionLifetime;

use super::owner;
use super::pending::{self, Pending};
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
    /// The process that made it (`owner::me`); empty in a record written
    /// before owners were, whose process is long gone.
    #[serde(default)]
    pub owner: String,
}

/// The most sessions remembered as this process's own.
const OURS_MAX: usize = 64;

/// Every session this process made for a bare window, in a window or not:
/// none of them is ever a window's home, even while it is being ended.
static OURS: Mutex<Vec<SessionKey>> = Mutex::new(Vec::new());

/// Whether this process made session `key` for a bare window.
pub(super) fn ours(key: &SessionKey) -> bool {
    OURS.lock().is_ok_and(|ours| ours.contains(key))
}

fn own(key: SessionKey) {
    let Ok(mut ours) = OURS.lock() else { return };
    if ours.contains(&key) {
        return;
    }
    if ours.len() == OURS_MAX {
        ours.remove(0);
    }
    ours.push(key);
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
/// authority, or `in_use` (in a window of some running app), is kept
/// untouched.
pub(super) fn sweep(
    made: &[Made],
    topology: &Topology,
    in_use: impl Fn(&Made) -> bool,
) -> (Vec<SessionKey>, Vec<Made>) {
    let authority = topology.authority.map(|authority| authority.to_string());
    let (mut end, mut keep) = (Vec::new(), Vec::new());
    for record in made {
        let key = record.session;
        if in_use(record) {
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

/// Whether `record`'s session is in a window now. This process knows its
/// own windows; another process's record stands for as long as that
/// process runs, which its mark under `marks` tells.
pub(super) fn in_use(marks: Option<&Path>, record: &Made) -> bool {
    if record.owner == owner::me() {
        return held(&record.session);
    }
    marks.is_some_and(|dir| owner::alive(dir, &record.owner))
}

impl Desk {
    /// The folder the app's processes keep their marks in: the settings
    /// file's. None for settings kept in memory, which no process shares.
    fn bare_marks(&self) -> Option<PathBuf> {
        Some(self.prefs.path()?.parent()?.to_path_buf())
    }

    /// The authority of the server on screen, as the records name it.
    pub(super) fn bare_authority(&self) -> String {
        (self.connection.topology.as_ref())
            .and_then(|topology| topology.authority)
            .map_or_else(String::new, |authority| authority.to_string())
    }

    /// Put the session `key` on record as this window's.
    pub(super) fn claim_bare(&mut self, key: SessionKey) {
        hold(key);
        own(key);
        if let Some(marks) = self.bare_marks() {
            owner::mark(&marks);
        }
        let record = Made {
            authority: self.bare_authority(),
            session: key,
            owner: owner::me().to_owned(),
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

    /// Once per connection, when its topology is keyed, and again when an
    /// unanswered create has had time to settle: end the sessions this app
    /// made earlier and never ended. A nested terminal UI left attached
    /// would go on sizing the session it attached. A replaced connection
    /// counts its transports from one again, so a connection is told by
    /// both its numbers.
    pub(super) fn reap_bare(&mut self, client: &Client) {
        let connection = (self.connection.namespace(), self.connection.view_epoch);
        let aside = &self.features.scenes.bare;
        let due = aside.reap_at.is_some_and(|at| self.clock >= at);
        if aside.reaped == Some(connection) && !due {
            return;
        }
        if (self.connection.topology.as_ref()).is_none_or(|t| t.authority.is_none()) {
            return;
        }
        self.features.scenes.bare.reaped = Some(connection);
        self.features.scenes.bare.reap_at = None;
        // Another window may have made one since this one read the file.
        self.prefs.reread();
        let made: Vec<Made> = crate::prefs_value::get(&self.prefs, PREF).unwrap_or_default();
        let created: Vec<Pending> =
            crate::prefs_value::get(&self.prefs, pending::PREF).unwrap_or_default();
        let Some(topology) = self.connection.topology.as_ref() else {
            return;
        };
        let marks = self.bare_marks();
        let (mut end, keep) = sweep(&made, topology, |record| in_use(marks.as_deref(), record));
        let swept = pending::sweep(&created, &made, topology, pending::now());
        end.extend(swept.end);
        for key in end {
            let _ = client.with_control(|control| control.kill_session(key));
        }
        // Drop what the sweep dropped and no more: another process may
        // have put a record down since the read above.
        if keep != made {
            let gone = |record: &Made| made.contains(record) && !keep.contains(record);
            let _ =
                (self.prefs).update::<Vec<Made>>(PREF, |all| all.retain(|record| !gone(record)));
        }
        if swept.keep != created {
            let gone = |record: &Pending| created.contains(record) && !swept.keep.contains(record);
            let _ = (self.prefs)
                .update::<Vec<Pending>>(pending::PREF, |all| all.retain(|record| !gone(record)));
        }
        if swept.young {
            self.bare_create_unanswered();
        }
    }
}
