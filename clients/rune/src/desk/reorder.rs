//! Tabs and sessions in their server order: a step along it, and a tab
//! moved to another session. The server owns every resulting order and
//! membership change.

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use phux_client_runtime::Client;
use phux_client_runtime::control::SessionDescriptor;
use phux_client_runtime::session_order::{self, SESSION_ORDER_KEY};
use phux_protocol::ids::SessionKey;
use phux_protocol::wire::frame::{Scope, WHOAMI_KEY, WhoamiRecord};

use super::Desk;
use crate::creature::{self, Stats};

mod keyed;
mod tab_order;

/// How long an order this window wrote shows without the server echoing
/// it. A write refused or lost never echoes; the server's order comes back.
const ECHO_PATIENCE: Duration = Duration::from_secs(3);

#[derive(Default, Debug)]
pub struct Reorder {
    /// The server's session order, as last heard.
    order: Vec<SessionKey>,
    /// An order this window wrote, shown over the server's until it echoes
    /// it or [`ECHO_PATIENCE`] passes.
    written: Option<(Vec<SessionKey>, Instant)>,
    /// A tab order this window wrote, shown over the arrangement's until
    /// it echoes it (`tab_order`).
    written_tabs: Option<(Vec<[u8; 16]>, Instant)>,
    /// The client the order key is watched on.
    watching: Weak<Client>,
}

impl Reorder {
    /// The session order shown: one this window wrote, while it waits for
    /// the echo, else the server's as last heard.
    pub fn order(&self) -> &[SessionKey] {
        self.written
            .as_ref()
            .filter(|(_, at)| at.elapsed() < ECHO_PATIENCE)
            .map_or(&self.order, |(order, _)| order)
    }

    /// An order written here waits for the server's echo.
    pub(crate) const fn ahead(&self) -> bool {
        self.written.is_some()
    }

    /// Forget an order written to a server this window may no longer have.
    pub(crate) fn forget_written(&mut self) {
        self.written = None;
    }

    /// The server's order as heard: it settles an order written here once
    /// it is that order.
    fn heard(&mut self, order: Vec<SessionKey>) {
        if self.written.as_ref().is_some_and(|(w, _)| *w == order) {
            self.written = None;
        }
        self.order = order;
    }

    /// An order written here that waited too long goes. True when it did.
    fn give_up(&mut self) -> bool {
        self.written
            .take_if(|(_, at)| at.elapsed() >= ECHO_PATIENCE)
            .is_some()
    }

    /// Age the written order by `by`, as if it had been waiting that long.
    #[cfg(test)]
    pub(crate) fn age(&mut self, by: Duration) {
        if let Some((_, at)) = self.written.as_mut() {
            *at = at.checked_sub(by).unwrap_or(*at);
        }
    }
}

/// Move tab `from`'s group in `doc` to where `to`'s is.
fn move_group(
    doc: &mut phux_client_core::layout::ArrangementDoc,
    from: [u8; 16],
    to: [u8; 16],
) -> bool {
    let at = |id| doc.groups.iter().position(|g| g.id == id);
    let (Some(a), Some(b)) = (at(from), at(to)) else {
        return false;
    };
    doc.move_group(a, b)
}

/// `keys` with `from` moved to where `to` stands in it: a drop's index is
/// in the whole stored order, never within a group.
fn moved(mut keys: Vec<SessionKey>, from: SessionKey, to: SessionKey) -> Option<Vec<SessionKey>> {
    let at = |keys: &[SessionKey], key| keys.iter().position(|k| *k == key);
    let (from, to) = (at(&keys, from)?, at(&keys, to)?);
    let key = keys.remove(from);
    keys.insert(to, key);
    Some(keys)
}

impl Desk {
    /// The sessions as the sidebar lists them: the stored order, then the
    /// rest as the server lists them. The quick terminal's is the panel's.
    pub fn ordered_sessions(&self) -> Vec<&SessionDescriptor> {
        let all = self.connection.topology.iter().flat_map(|t| &t.sessions);
        let listed = |s: &&SessionDescriptor| !super::home::hidden(&s.name);
        let mut sessions: Vec<_> = all.filter(listed).collect();
        session_order::list(
            &mut sessions,
            self.connection.reorder.order(),
            |s| s.key,
            |s| s.touched,
        );
        sessions
    }

    /// Move a tab's group to where `to`'s is, in the session's arrangement,
    /// and in the strip at once. True when the move was sent to the server.
    fn move_tab(&mut self, from: [u8; 16], to: [u8; 16]) -> bool {
        let Some(client) = self.connection.client.clone() else {
            return false;
        };
        let Some((base, mut doc)) = self.arrangement(&client) else {
            return false;
        };
        let moved = move_group(&mut doc, from, to)
            && self.write_arrangement(&client, base, &doc, "Tab not moved");
        if moved {
            self.tab_moved_here(from, to);
        }
        moved
    }

    /// Move a session to where `to` is, writing the whole order back. The
    /// sidebar takes the new order at once, so the dropped session lands
    /// where it was let go rather than going back until the server echoes;
    /// a write that never echoes gives way to the server's order. True when
    /// the order was sent to the server.
    fn move_session(&mut self, from: SessionKey, to: SessionKey) -> bool {
        let Some(client) = self.connection.client.clone() else {
            return false;
        };
        let keys = self
            .ordered_sessions()
            .iter()
            .filter_map(|s| s.key)
            .collect();
        let Some(keys) = moved(keys, from, to) else {
            return false;
        };
        let (key, value) = (SESSION_ORDER_KEY.to_owned(), session_order::encode(&keys));
        // Queued on the connection: the write has no local failure to hear.
        client.with_control(|control| control.set_metadata(Scope::Global, key, value));
        self.connection.reorder.written = Some((keys, Instant::now()));
        true
    }

    /// The one drain of this window's watched Global keys: the session
    /// order, watched on every client, and the agent
    /// stats the fleet views ask for. True when either changed.
    pub(super) fn take_globals(&mut self, client: &Arc<Client>) -> bool {
        let mut changed =
            if Weak::ptr_eq(&self.connection.reorder.watching, &Arc::downgrade(client)) {
                false
            } else {
                // Remembered by the runtime, and asked again on every attach.
                let _ = client.with_control(|control| {
                    control.watch_global_metadata(SESSION_ORDER_KEY.to_owned())
                });
                // The phone's About names the computer's phux.
                let _ = client
                    .with_control(|control| control.watch_global_metadata(WHOAMI_KEY.to_owned()));
                self.connection.reorder.watching = Arc::downgrade(client);
                let written = self.connection.reorder.written.take().is_some();
                !std::mem::take(&mut self.connection.reorder.order).is_empty() || written
            };
        for value in
            client.with_control(phux_client_runtime::control::ControlPlane::take_global_metadata)
        {
            if value.key == SESSION_ORDER_KEY {
                (self.connection.reorder).heard(session_order::decode(value.value.as_deref()));
                changed = true;
            } else if value.key == WHOAMI_KEY {
                let record = (value.value.as_deref())
                    .and_then(|bytes| serde_json::from_slice::<WhoamiRecord>(bytes).ok());
                if let Some(native) = self.native.as_mut() {
                    native.server = record.map(|r| (r.host, r.server_version));
                }
                changed = true;
            } else if value.key == creature::KEY {
                self.fleet.here = Stats::parse(value.value.as_deref(), self.clock);
                changed = true;
            }
        }
        changed |= self.connection.reorder.give_up();
        changed |= self.give_up_tab_order(client);
        changed
    }
}

#[cfg(test)]
mod tests;
