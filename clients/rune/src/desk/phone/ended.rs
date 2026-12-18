//! The session on screen ending under the phone, killed from elsewhere or
//! closed here: the phone shows one session at a time, so it lands on
//! Sessions and says so instead of quietly opening another session's pane.
//!
//! A restarting server is no session ending: it stops every pane before it
//! drops the connection and restores them after, so its last roster can
//! lack the session for a moment. Only a session missing from a live
//! connection's rosters for [`SETTLE`] has ended.

use phux_client_runtime::control::Status;
use phux_protocol::text::quoted;

use crate::desk::{Desk, NoticeKind};

/// How long a live connection's rosters must lack the session before it
/// counts as ended: a stopping server drops the connection well within it.
const SETTLE: f64 = 1.0;

#[derive(Debug, Clone, Default)]
pub(crate) struct Ended {
    /// The session of the pane that last left the screen: id, name, and the
    /// connection that listed it.
    left: Option<(u32, String, u64)>,
    /// The clock when the rosters first lacked `left`.
    missing: Option<f64>,
    /// Parked on Sessions: no pane opens by itself until one is chosen.
    parked: bool,
}

impl Desk {
    /// Note the session of the pane on the phone's screen, while there is
    /// one: its end may come before or after its panes'.
    pub(in crate::desk) fn phone_note_session(&mut self) {
        let epoch = self.connection.view_epoch;
        let left = (self.connection.shown.as_ref()).and_then(|shown| {
            let topology = self.connection.topology.as_ref()?;
            let id = crate::desk::view_intent::resource_session(topology, &shown.resource)?;
            Some((id, topology.session(id)?.name.clone(), epoch))
        });
        if let (Some(phone), Some(left)) = (self.phone.as_mut(), left) {
            phone.ended.left = Some(left);
            phone.ended.missing = None;
        }
    }

    /// Whether the phone keeps no pane on screen by itself: the session it
    /// showed ended, so it lands on Sessions with a note, once; or it may
    /// have, and the phone waits to see.
    pub(in crate::desk) fn phone_session_ended(&mut self) -> bool {
        let (clock, epoch) = (self.clock, self.connection.view_epoch);
        let live = self.connection.status == Status::Attached;
        let topology = self.connection.topology.as_ref();
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        let ended = &mut phone.ended;
        if ended.parked {
            return true;
        }
        let Some((id, _, seen)) = &ended.left else {
            return false;
        };
        // Listed by a connection since gone: a restart, not an ending.
        if *seen != epoch {
            *ended = Ended::default();
            return false;
        }
        if topology.is_none_or(|t| t.session(*id).is_some()) {
            ended.missing = None;
            return false;
        }
        if !live {
            ended.missing = None;
            return true;
        }
        let since = *ended.missing.get_or_insert(clock);
        if clock - since < SETTLE {
            return true;
        }
        let name = ended.left.take().map(|(_, name, _)| name);
        self.park_phone_on_sessions();
        if let Some(name) = name {
            self.say(NoticeKind::Info, format!("Session {} ended", quoted(&name)));
        }
        true
    }

    /// The phone is waiting to see whether its session ended: poll again.
    pub(in crate::desk) fn phone_session_ending(&self) -> bool {
        (self.phone.as_ref()).is_some_and(|p| !p.ended.parked && p.ended.missing.is_some())
    }

    /// Parked on Sessions: nothing is on its way to the stage.
    pub(in crate::desk) fn phone_parked(&self) -> bool {
        (self.phone.as_ref()).is_some_and(|p| p.ended.parked)
    }

    /// Sessions, with no pane opening under it until one is picked.
    pub(in crate::desk) fn park_phone_on_sessions(&mut self) {
        if let Some(phone) = self.phone.as_mut() {
            phone.ended = Ended {
                parked: true,
                ..Ended::default()
            };
        }
        self.open_phone_sessions();
    }

    /// A pane chosen: the phone opens panes again.
    pub(in crate::desk) fn phone_unpark(&mut self) {
        if let Some(phone) = self.phone.as_mut() {
            phone.ended = Ended::default();
        }
    }
}
