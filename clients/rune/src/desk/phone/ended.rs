//! The session on screen ending under the phone, killed from elsewhere or
//! closed here: the phone shows one session at a time, so it lands on
//! Sessions and says so instead of quietly opening another session's pane.

use phux_protocol::text::quoted;

use crate::desk::{Desk, NoticeKind};

#[derive(Debug, Clone, Default)]
pub(crate) struct Ended {
    /// The session of the pane that last left the screen: id and name.
    left: Option<(u32, String)>,
    /// Parked on Sessions: no pane opens by itself until one is chosen.
    parked: bool,
}

impl Desk {
    /// Note the session of the pane on the phone's screen, while there is
    /// one: its end may come before or after its panes'.
    pub(in crate::desk) fn phone_note_session(&mut self) {
        let left = (self.connection.shown.as_ref()).and_then(|shown| {
            let topology = self.connection.topology.as_ref()?;
            let id = crate::desk::view_intent::resource_session(topology, &shown.resource)?;
            Some((id, topology.session(id)?.name.clone()))
        });
        if let (Some(phone), Some(left)) = (self.phone.as_mut(), left) {
            phone.ended.left = Some(left);
        }
    }

    /// Whether the phone keeps no pane on screen by itself: the session it
    /// showed ended, so it lands on Sessions with a note, once.
    pub(in crate::desk) fn phone_session_ended(&mut self) -> bool {
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        if phone.ended.parked {
            return true;
        }
        let topology = self.connection.topology.as_ref();
        let Some((_, name)) = (phone.ended.left)
            .take_if(|(id, _)| topology.is_some_and(|t| t.session(*id).is_none()))
        else {
            return false;
        };
        self.park_phone_on_sessions();
        self.say(NoticeKind::Info, format!("Session {} ended", quoted(&name)));
        true
    }

    /// Sessions, with no pane opening under it until one is picked.
    pub(in crate::desk) fn park_phone_on_sessions(&mut self) {
        if let Some(phone) = self.phone.as_mut() {
            phone.ended = Ended {
                left: None,
                parked: true,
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
