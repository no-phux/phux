//! A switch to another terminal on its way, however it was asked for: a
//! page paged, a Sessions row picked, Open in the switcher. The old
//! terminal leaves the stage at once; the session on its way stands in
//! its place until the new terminal's first frame, with a quiet cue if
//! that takes a while.

use crate::desk::Desk;

/// A switch on its way, however it was asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Switch {
    /// The stage no longer shows the old terminal: it shows the session
    /// on its way ([`Covered`]) until that one's first frame.
    pub covered: Option<Covered>,
    /// A Sessions row was picked: the page stays up over the old terminal
    /// until the pane's first frame, or [`PICK_HOLD`], since when.
    pub picked: Option<f64>,
}

/// The session a switch goes to, standing on the stage in place of the
/// terminal that is going.
#[derive(Debug, Clone, PartialEq)]
pub struct Covered {
    /// The session's name, as the title will name it.
    pub name: String,
    pub since: f64,
    /// Long enough on the way that a quiet cue says so ([`CUE`]).
    pub cue: bool,
}

/// How long Sessions stays up after a row is picked, waiting on its
/// pane's first frame, before it goes onto where that pane will be.
pub(crate) const PICK_HOLD: f64 = 0.25;
/// How long a switch is on its way before a quiet cue says so: a fast
/// server's never shows one.
pub(crate) const CUE: f64 = 0.3;

impl Desk {
    /// The name of the session `terminal` belongs to, by the topology.
    pub fn session_of_terminal(&self, terminal: &phux_protocol::ids::ResourceId) -> Option<String> {
        let topology = self.connection.topology.as_ref()?;
        let session = topology.pane(terminal)?.session_id;
        Some(topology.session(session)?.name.clone())
    }

    /// A terminal was asked for and is not on screen yet.
    pub fn switch_pending(&self) -> bool {
        self.connection
            .wanted
            .as_ref()
            .is_some_and(|(wanted, _)| self.shown_resource() != Some(wanted))
    }

    /// What stands on the stage for the switch now on its way: the name of
    /// the session it goes to. `None` when nothing is on its way.
    pub(in crate::desk::phone) fn covering(&self, clock: f64) -> Option<Covered> {
        let (wanted, _) = self.connection.wanted.as_ref()?;
        let name = self
            .session_of_terminal(wanted)
            .or_else(|| self.selected_session_name())?;
        Some(Covered {
            name,
            since: clock,
            cue: false,
        })
    }

    /// The switch's clockwork, once a poll: what stood in for the old
    /// terminal goes once the new one shows (or the switch fell through),
    /// and its quiet cue comes once it has been on its way a while. Both
    /// move. True when the stage changed.
    pub(super) fn settle_switch(&mut self, pending: bool, tx: &mut rune::Tx) -> bool {
        let clock = self.clock;
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        let Some(covered) = phone.swipe.switch.covered.as_mut() else {
            return false;
        };
        let since = clock - covered.since;
        if !pending {
            phone.swipe.switch.covered = None;
        } else if covered.cue {
            return false;
        } else if since >= CUE {
            covered.cue = true;
        } else {
            tx.wake_after(std::time::Duration::from_secs_f64(CUE - since));
            return false;
        }
        tx.animated();
        true
    }
}
