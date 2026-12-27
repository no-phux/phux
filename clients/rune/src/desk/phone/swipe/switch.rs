//! A switch to another terminal on its way, however it was asked for: a
//! page paged, a Sessions row picked, Open in the switcher. The old
//! terminal leaves the stage at once; the session on its way stands in
//! its place until the new terminal shows at the phone's size, with a
//! quiet cue if that takes a while. A switch the server never answers
//! falls through after [`GIVE_UP`], the old terminal back on the stage.
//! While something stands in, the terminal under it takes no input.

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
/// How long a switch stands in before it falls through: as long as a
/// wanted terminal is waited on before it is taken for gone.
pub(crate) const GIVE_UP: f64 = 5.0;

impl Desk {
    /// The name of the session `terminal` belongs to, by the topology.
    pub fn session_of_terminal(&self, terminal: &phux_protocol::ids::ResourceId) -> Option<String> {
        let topology = self.connection.topology.as_ref()?;
        let session = topology.pane(terminal)?.session_id;
        Some(topology.session(session)?.name.clone())
    }

    /// A terminal was asked for and is not on screen yet.
    /// Never over protocol 2, whose page stands there at once.
    pub fn switch_pending(&self) -> bool {
        if self.shows_two() {
            return false;
        }
        self.connection
            .wanted
            .as_ref()
            .is_some_and(|(wanted, _)| self.shown_resource() != Some(wanted))
    }

    /// A newly created session is still awaiting its receipt or seed pane.
    pub(crate) fn session_creation_pending(&self) -> bool {
        self.connection.pending_session.is_some()
            && (self.link.creating.is_some()
                || (self.link.created.is_some()
                    && self
                        .link
                        .created_target
                        .as_ref()
                        .is_none_or(|target| self.shown_resource() != Some(target))))
    }

    /// Whether a switch or session creation still waits on its destination
    /// frame at the phone's size.
    pub(in crate::desk::phone) fn switch_unsettled(&self) -> bool {
        !self.shows_two()
            && (self.switch_pending()
                || self.session_creation_pending()
                || self.phone_fitting_shown())
    }

    /// Something stands on the stage in place of the terminal: what the
    /// terminal there takes no input while.
    pub fn switch_covers(&self) -> bool {
        self.phone
            .as_ref()
            .is_some_and(|phone| phone.swipe.switch.covered.is_some())
    }

    /// Whether `terminal`'s pane takes the phone's touches: the one on
    /// screen, with nothing standing in over it.
    pub fn phone_touches(&self, terminal: &phux_protocol::ids::ResourceId) -> bool {
        self.shown_resource() == Some(terminal) && !self.switch_covers()
    }

    /// The session the phone is in, as its bar and lists say: the one a
    /// switch stands in for, else the drawn terminal's, else the
    /// selected one. A session is selected the moment it is asked for,
    /// before anything of it is on screen.
    pub fn phone_current_session(&self) -> Option<String> {
        if let Some(covered) = self
            .phone
            .as_ref()
            .and_then(|p| p.swipe.switch.covered.as_ref())
        {
            return Some(covered.name.clone());
        }
        self.shown_resource()
            .and_then(|id| self.session_of_terminal(id))
            .or_else(|| self.connection.pending_session.clone())
            .or_else(|| self.selected_session_name())
    }

    /// What stands on the stage for the switch now on its way: the name of
    /// the session it goes to. `None` when nothing is on its way.
    pub(in crate::desk::phone) fn covering(&self, clock: f64) -> Option<Covered> {
        let name = self
            .connection
            .wanted
            .as_ref()
            .map(|(id, _)| id)
            .or_else(|| self.shown_resource())
            .and_then(|terminal| self.session_of_terminal(terminal))
            .or_else(|| self.connection.pending_session.clone())
            .or_else(|| self.selected_session_name())?;
        Some(Covered {
            name,
            since: clock,
            cue: false,
        })
    }

    /// A switch that stood in until [`GIVE_UP`] is given up, not left
    /// waiting under the old terminal back on the stage: keys held for it
    /// go (`Desk::switch_failed`), so the terminal in sight takes the next.
    fn fall_through(&mut self) {
        if let Some((_, target)) = self.pending_switch() {
            self.switch_failed(&target);
        }
    }

    /// The switch's clockwork, once a poll: what stood in for the old
    /// terminal goes once the new one shows at its size (`unsettled` no
    /// longer), or the switch fell through ([`GIVE_UP`]), and its quiet
    /// cue comes once it has been on its way a while. Both move. True
    /// when the stage changed.
    pub(super) fn settle_switch(&mut self, unsettled: bool, tx: &mut rune::Tx) -> bool {
        let clock = self.clock;
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        let Some(covered) = phone.swipe.switch.covered.as_mut() else {
            return false;
        };
        let since = clock - covered.since;
        if !unsettled || since >= GIVE_UP {
            phone.swipe.switch.covered = None;
            self.fall_through();
            tx.animated();
            return true;
        }
        // Keep the give-up deadline armed even on the poll that raises the
        // cue: with no animation frame after it, only this wake can end a
        // switch that never lands.
        let cue_changed = !covered.cue && since >= CUE;
        covered.cue |= cue_changed;
        let deadline = if covered.cue { GIVE_UP } else { CUE };
        tx.wake_after_key(
            rune::WakeKey::new(0x7377_6974_6368_7569),
            std::time::Duration::from_secs_f64(deadline - since),
        );
        if cue_changed {
            tx.animated();
        }
        cue_changed
    }
}
