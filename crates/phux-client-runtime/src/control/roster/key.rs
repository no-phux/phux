//! The Terminal-scoped metadata keys the roster follows.

use phux_protocol::wire::frame::{
    RESOURCE_AGENT_KEY, RESOURCE_ASKED_KEY, RESOURCE_NOTE_KEY, RESOURCE_NOTIFY_KEY,
    RESOURCE_PANE_OCCUPANT_KEY, RESOURCE_PARENT_KEY, RESOURCE_PORTS_KEY, RESOURCE_RECAP_KEY,
    RESOURCE_SIZED_BY_KEY, RESOURCE_UNSEEN_KEY,
};

/// The Terminal-scoped keys every inventoried terminal is subscribed to and
/// read, in that order (the ports only once followed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RosterKey {
    /// `phux.agent/v1`.
    Agent,
    /// `phux.agent.asked/v1`.
    Asked,
    /// `phux.pane-occupant/v1`, for its `background` flag and foreground.
    Occupant,
    /// `phux.note/v1`: only a live change is news; a read is the baseline.
    Note,
    /// `phux.notify/v1`: the pane's notify mode.
    Notify,
    /// `phux.parent/v1`: the pane it was started from.
    Parent,
    /// `phux.unseen/v1`: what happened since anyone last looked.
    Unseen,
    /// `phux.sized-by/v1`: which client's view last set the pane's grid size.
    SizedBy,
    /// `phux.ports/v1`: the TCP ports its process tree listens on.
    Ports,
    /// `phux.recap/v1`: what its agent's last turn did.
    Recap,
}

impl RosterKey {
    pub(super) const ALL: [Self; 10] = [
        Self::Agent,
        Self::Asked,
        Self::Occupant,
        Self::Note,
        Self::Notify,
        Self::Parent,
        Self::Unseen,
        Self::SizedBy,
        Self::Ports,
        Self::Recap,
    ];

    pub(super) const fn wire(self) -> &'static str {
        match self {
            Self::Agent => RESOURCE_AGENT_KEY,
            Self::Asked => RESOURCE_ASKED_KEY,
            Self::Occupant => RESOURCE_PANE_OCCUPANT_KEY,
            Self::Note => RESOURCE_NOTE_KEY,
            Self::Notify => RESOURCE_NOTIFY_KEY,
            Self::Parent => RESOURCE_PARENT_KEY,
            Self::Unseen => RESOURCE_UNSEEN_KEY,
            Self::SizedBy => RESOURCE_SIZED_BY_KEY,
            Self::Ports => RESOURCE_PORTS_KEY,
            Self::Recap => RESOURCE_RECAP_KEY,
        }
    }

    /// Whether a hub serves this key for a satellite pane. A hub mirrors
    /// the agent declaration and the asked flag; the occupant
    /// record stays on the satellite's own server, and the hub answers a
    /// subscription to it with an `UNSUPPORTED_SATELLITE_ROUTE` push that a
    /// consumer would surface as a refused request on every connect.
    pub(super) const fn federates(self) -> bool {
        // ponytail: a hub doesn't mirror notes or recaps; a satellite pane's show
        // when its own server is attached.
        !matches!(
            self,
            Self::Occupant
                | Self::Note
                | Self::Notify
                | Self::Parent
                | Self::Unseen
                | Self::SizedBy
                | Self::Ports
                | Self::Recap
        )
    }

    pub(super) fn from_wire(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|candidate| candidate.wire() == key)
    }
}
