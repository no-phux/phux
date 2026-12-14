//! Client-local focus transition, one-entry MRU and visit bookkeeping. Focus is
//! consumer-local: never serialized or sent over the wire. The
//! panes hear about it only as DEC 1004 reports ([`FocusReports`]).

use phux_protocol::ResourceId;
use phux_protocol::input::focus::FocusEvent;

use crate::layout::{self, ArrangementDoc};

/// What the panes have heard about keyboard focus (DEC 1004). The pane that
/// takes keys hears focus-in once; the pane it leaves, by a pane, tab or
/// session switch or the outer window losing focus, hears focus-out. Rune
/// keeps the same rule (`clients/rune/src/desk/sessions.rs`, `sync_focus`).
/// The server drops a report for a pane that hasn't turned 1004 on.
#[derive(Debug)]
pub(super) struct FocusReports {
    /// The pane last told it gained focus.
    told: Option<ResourceId>,
    /// The outer terminal window's focus. A terminal that never reports
    /// counts as focused.
    outer: bool,
}

impl Default for FocusReports {
    fn default() -> Self {
        Self {
            told: None,
            outer: true,
        }
    }
}

impl FocusReports {
    /// Whether the outer terminal window has focus.
    pub(super) const fn outer(&self) -> bool {
        self.outer
    }

    /// Follow the outer terminal window's focus.
    pub(super) const fn set_outer(&mut self, focused: bool) {
        self.outer = focused;
    }

    /// The reports that bring the panes up to date with `keyboard`, the pane
    /// that takes keys now (`None` when leaving the session): focus-out to
    /// the pane last told, then focus-in to the new one. A pane `routable`
    /// refuses hears nothing, and a focus-in it missed is offered again on
    /// the next call.
    pub(super) fn owed(
        &mut self,
        keyboard: Option<&ResourceId>,
        routable: impl Fn(&ResourceId) -> bool,
    ) -> Vec<(ResourceId, FocusEvent)> {
        let wanted = keyboard.filter(|_| self.outer);
        if self.told.as_ref() == wanted {
            return Vec::new();
        }
        let mut owed = Vec::with_capacity(2);
        if let Some(old) = self.told.take()
            && routable(&old)
        {
            owed.push((old, FocusEvent::Lost));
        }
        if let Some(new) = wanted
            && routable(new)
        {
            self.told = Some(new.clone());
            owed.push((new.clone(), FocusEvent::Gained));
        }
        owed
    }
}

/// Client-local pane focus and the session names this client has attached.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct FocusHistory {
    previous: Option<ResourceId>,
    /// The pane focused in the tab this client last switched away from. A
    /// pane names its tab however tabs are reordered.
    // ponytail: only tab switches record it; a jump made by `last-pane` or
    // a picker does not. Record at the focus transition if that matters.
    left_window: Option<ResourceId>,
    /// Attached session names, oldest first. Not persisted.
    sessions: Vec<String>,
    /// Visited panes for `navigate-back` and `navigate-forward`.
    pub(super) visits: Visits,
}

impl FocusHistory {
    /// Seed history in focused dispatcher tests.
    #[cfg(test)]
    pub(super) const fn with_previous(previous: ResourceId) -> Self {
        Self {
            previous: Some(previous),
            left_window: None,
            sessions: Vec::new(),
            visits: Visits {
                places: Vec::new(),
                wheres: Vec::new(),
                at: 0,
            },
        }
    }

    /// Remember `name` unless it is empty or already the newest entry.
    pub(super) fn remember_session(&mut self, name: &str) {
        if name.is_empty() {
            return;
        }
        if self.sessions.last().is_none_or(|last| last != name) {
            self.sessions.push(name.to_owned());
        }
    }

    /// Attached session names, oldest first.
    pub(super) fn session_names(&self) -> &[String] {
        &self.sessions
    }

    /// The session history, handed to the next session's loop on a switch:
    /// each switch rebuilds the loop, and an empty history broke
    /// `last-session` (C-a `)`) after every switch.
    pub(super) fn take_sessions(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sessions)
    }

    /// Continue a history [`Self::take_sessions`] carried over a switch.
    pub(super) fn adopt_sessions(&mut self, names: Vec<String>) {
        self.sessions = names;
    }

    /// Replace the session history. Dispatcher tests seed a known MRU.
    #[cfg(test)]
    pub(super) fn set_sessions(&mut self, names: Vec<String>) {
        self.sessions = names;
    }

    /// Remember the tab being left by the pane focused in it.
    pub(super) fn leave_window(&mut self, focus: Option<ResourceId>) {
        self.left_window = focus;
    }

    /// The pane that names the tab last left, for `last-tab`.
    pub(super) const fn left_window(&self) -> Option<&ResourceId> {
        self.left_window.as_ref()
    }

    /// Apply one focus transition and remember the pane being left.
    pub(super) fn transition(
        &mut self,
        current: &mut Option<ResourceId>,
        next: Option<ResourceId>,
    ) {
        if *current != next {
            self.previous.clone_from(current);
            *current = next;
        }
    }

    /// Record a transition performed by an async/reconcile helper that owns
    /// the focused pointer while it runs.
    pub(super) fn observe(&mut self, before: Option<ResourceId>, after: Option<&ResourceId>) {
        if before.as_ref() != after {
            self.previous = before;
        }
    }

    /// Return the live jump-back target, clearing stale/self references.
    pub(super) fn target(
        &mut self,
        current: Option<&ResourceId>,
        workspace: &ArrangementDoc,
    ) -> Option<ResourceId> {
        self.repair(current, workspace);
        self.previous.clone()
    }

    /// Drop history when its pane closed/disappeared or equals current focus.
    pub(super) fn repair(&mut self, current: Option<&ResourceId>, workspace: &ArrangementDoc) {
        let valid = self.previous.as_ref().is_some_and(|previous| {
            Some(previous) != current
                && workspace.groups.iter().any(|window| {
                    window
                        .state
                        .tree
                        .as_ref()
                        .is_some_and(|tree| layout::leaves(tree).contains(previous))
                })
        });
        if !valid {
            self.previous = None;
        }
    }

    /// The pane focused before the current one, as last recorded.
    #[cfg(test)]
    pub(super) const fn previous(&self) -> Option<&ResourceId> {
        self.previous.as_ref()
    }
}

/// The panes this client visited, oldest first, and the one it is on. A
/// pane names its tab and session, so this walks all three; a place on
/// another machine is reached with `switch-host`. Carried across that
/// hand-off ([`Visits::handoff`]), not persisted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Visits {
    places: Vec<ResourceId>,
    /// Where each place is, index for index.
    wheres: Vec<Where>,
    at: usize,
}

/// The machine and session a visited place is in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Where {
    /// Its `phux.hosts/v1` row name; `None` for the attached server.
    host: Option<String>,
    session: String,
}

impl Visits {
    /// Most places remembered; the oldest go first.
    const LIMIT: usize = 64;

    /// Record arriving at `pane` in `session`. Arriving where the cursor
    /// already is (a back or forward landing) records nothing; anywhere else
    /// drops the forward part.
    pub(super) fn visit(&mut self, pane: ResourceId, session: &str) {
        let here = self.wheres.get(self.at).is_some_and(|w| w.host.is_none());
        if here && self.places.get(self.at) == Some(&pane) {
            return;
        }
        self.places.truncate(self.at + 1);
        self.wheres.truncate(self.at + 1);
        self.places.push(pane);
        self.wheres.push(Where {
            host: None,
            session: session.to_owned(),
        });
        if self.places.len() > Self::LIMIT {
            self.places.remove(0);
            self.wheres.remove(0);
        }
        self.at = self.places.len() - 1;
    }

    /// Step back (or forward) to the nearest place `live` still holds,
    /// skipping the rest, and move the cursor there. A place on another
    /// machine counts as live; [`Self::elsewhere`] names it.
    pub(super) fn step(
        &mut self,
        back: bool,
        live: impl Fn(&ResourceId) -> bool,
    ) -> Option<ResourceId> {
        let alive = |i: &usize| self.wheres[*i].host.is_some() || live(&self.places[*i]);
        let found = if back {
            (0..self.at).rev().find(alive)
        } else {
            (self.at + 1..self.places.len()).find(alive)
        };
        self.at = found?;
        Some(self.places[self.at].clone())
    }

    /// The machine and session of the place the cursor is on, when it is
    /// on another machine.
    pub(super) fn elsewhere(&self) -> Option<(&str, &str)> {
        let place = self.wheres.get(self.at)?;
        Some((place.host.as_deref()?, &place.session))
    }

    /// The place the cursor is on, when it is on the attached server.
    pub(super) fn here(&self) -> Option<&ResourceId> {
        let local = self.wheres.get(self.at)?.host.is_none();
        self.places.get(self.at).filter(|_| local)
    }

    /// The places on the attached server up to the cursor, oldest first:
    /// where a closing pane's focus goes back to.
    pub(super) fn trail(&self) -> Vec<ResourceId> {
        let end = (self.at + 1).min(self.places.len());
        (self.places[..end].iter().zip(&self.wheres))
            .filter(|(_, place)| place.host.is_none())
            .map(|(pane, _)| pane.clone())
            .collect()
    }

    /// This history for the `phux attach` a `switch-host` execs
    /// ([`crate::attach::hosts::VISITS_HANDOFF_ENV`]), naming this machine
    /// `origin`.
    pub(super) fn handoff(&self, origin: &str) -> String {
        let places: Vec<(&str, &str, String)> = (self.wheres.iter().zip(&self.places))
            .map(|(place, pane)| {
                let host = place.host.as_deref().unwrap_or(origin);
                let pane = phux_client::selector::format_terminal_id(pane);
                (host, place.session.as_str(), pane)
            })
            .collect();
        serde_json::to_string(&(self.at, places)).unwrap_or_default()
    }

    /// The history a hand-off passed, as seen from `origin`; `None` when it
    /// does not parse.
    pub(super) fn from_handoff(text: &str, origin: &str) -> Option<Self> {
        let (at, carried): (usize, Vec<(String, String, String)>) =
            serde_json::from_str(text).ok()?;
        let mut visits = Self::default();
        for (host, session, pane) in carried.into_iter().take(Self::LIMIT) {
            visits
                .places
                .push(phux_client::selector::parse(&pane).ok()?.explicit_id()?);
            let host = (host != origin).then_some(host);
            visits.wheres.push(Where { host, session });
        }
        visits.at = at.min(visits.places.len().checked_sub(1)?);
        Some(visits)
    }
}

/// The history a `switch-host` hand-off passed this process, once.
pub(super) fn take_handed_off() -> Option<Visits> {
    static TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if TAKEN.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    let origin = crate::attach::hosts::recorded_origin()?;
    Visits::from_handoff(
        &std::env::var(crate::attach::hosts::VISITS_HANDOFF_ENV).ok()?,
        origin.host_name(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tid(id: u32) -> ResourceId {
        ResourceId::local(id)
    }

    #[test]
    fn repeated_transitions_toggle_and_stale_history_is_cleared() {
        let mut workspace = ArrangementDoc::single(tid(1));
        workspace.add_group("2".to_owned(), tid(2));
        workspace.select(0);
        let mut current = Some(tid(1));
        let mut history = FocusHistory::default();

        history.transition(&mut current, Some(tid(2)));
        assert_eq!(history.target(current.as_ref(), &workspace), Some(tid(1)));
        history.transition(&mut current, Some(tid(1)));
        assert_eq!(history.target(current.as_ref(), &workspace), Some(tid(2)));

        workspace.groups.pop();
        history.repair(current.as_ref(), &workspace);
        assert_eq!(history.previous(), None);
    }

    /// A in this session, B in another, C: back twice and forward once
    /// lands on B; a closed pane is skipped; a new visit after going back
    /// drops the forward part; landings record nothing.
    #[test]
    fn visits_walk_back_and_forward() {
        let (a, b, c, d) = (tid(1), tid(2), tid(3), tid(4));
        let mut visits = Visits::default();
        for pane in [&a, &b, &c] {
            visits.visit(pane.clone(), "s");
        }
        let any = |_: &ResourceId| true;

        assert_eq!(visits.step(true, any), Some(b.clone()));
        visits.visit(b.clone(), "s");
        assert_eq!(visits.step(true, any), Some(a.clone()));
        visits.visit(a.clone(), "s");
        assert_eq!(visits.step(true, any), None, "nothing before A");
        assert_eq!(visits.step(false, any), Some(b.clone()));
        visits.visit(b.clone(), "s");
        assert_eq!(visits.trail(), [a.clone(), b.clone()]);

        // B closed: back from C skips it.
        assert_eq!(visits.step(false, any), Some(c));
        assert_eq!(visits.step(true, |id| *id != b), Some(a.clone()));

        // Somewhere new after going back drops B and C.
        visits.visit(d.clone(), "s");
        assert_eq!(visits.step(false, any), None);
        assert_eq!(visits.trail(), [a.clone(), d]);
        assert_eq!(visits.step(true, any), Some(a));
    }

    /// A on this machine, `switch-host` to mini and B there: back returns
    /// to A's machine and lands on A, forward goes to mini again, and each
    /// hand-off carries the history with every place naming its machine.
    #[test]
    fn visits_cross_a_host_switch_both_ways() -> Result<(), &'static str> {
        let (a, b) = (tid(1), tid(5));
        let any = |_: &ResourceId| true;
        let mut here = Visits::default();
        here.visit(a.clone(), "work");

        let mut mini = Visits::from_handoff(&here.handoff("local"), "mini").ok_or("parses")?;
        mini.visit(b.clone(), "phall");
        assert_eq!(mini.step(true, any), Some(a.clone()));
        assert_eq!(mini.elsewhere(), Some(("local", "work")));

        let mut back = Visits::from_handoff(&mini.handoff("mini"), "local").ok_or("parses")?;
        assert_eq!((back.here(), back.elsewhere()), (Some(&a), None));
        back.visit(a, "work");
        assert_eq!(back.step(false, any), Some(b));
        assert_eq!(back.elsewhere(), Some(("mini", "phall")));
        assert_eq!(Visits::from_handoff("not json", "local"), None);
        Ok(())
    }

    /// Local @2, then @3 on another machine, then local @4: closing @4
    /// goes back to @2, not to the local @3 that shares the remote one's id.
    #[test]
    fn closing_a_pane_skips_places_on_another_machine() -> Result<(), &'static str> {
        use crate::layout::{LayoutNode, LayoutState, SplitDir, split_at};
        let mut here = Visits::default();
        here.visit(tid(2), "s");
        let mut mini = Visits::from_handoff(&here.handoff("local"), "mini").ok_or("parses")?;
        mini.visit(tid(3), "s");
        let mut back = Visits::from_handoff(&mini.handoff("mini"), "local").ok_or("parses")?;
        back.visit(tid(4), "s");
        assert_eq!(back.trail(), [tid(2), tid(4)]);

        // 2 | 3 | 4, focused on 4: the pane beside it is the local 3.
        let tree = split_at(
            &LayoutNode::Leaf(tid(2)),
            &tid(2),
            &tid(3),
            SplitDir::Horizontal,
            0.5,
        );
        let tree = split_at(
            &tree.map_err(|_| "split")?,
            &tid(3),
            &tid(4),
            SplitDir::Horizontal,
            0.5,
        );
        let state = LayoutState {
            tree: Some(tree.map_err(|_| "split")?),
            focus: Some(tid(4)),
        };
        let out = crate::attach::actions::apply_terminal_closed(&state, &tid(4), &back.trail());
        assert_eq!(out.ok().and_then(|out| out.focus), Some(tid(2)));
        Ok(())
    }

    /// Each move tells the pane left and the pane reached exactly once; the
    /// outer window and leaving the session count as moves; a pane with no
    /// route yet is asked again once it has one.
    #[test]
    fn focus_reports_follow_every_move_once() {
        use FocusEvent::{Gained, Lost};
        let any = |_: &ResourceId| true;
        let mut reports = FocusReports::default();

        assert_eq!(reports.owed(Some(&tid(1)), any), vec![(tid(1), Gained)]);
        assert_eq!(reports.owed(Some(&tid(1)), any), vec![]);
        // Pane, tab or session switch: whatever moved the keyboard.
        assert_eq!(
            reports.owed(Some(&tid(2)), any),
            vec![(tid(1), Lost), (tid(2), Gained)]
        );
        // The outer window loses focus, then gets it back.
        reports.set_outer(false);
        assert_eq!(reports.owed(Some(&tid(2)), any), vec![(tid(2), Lost)]);
        assert_eq!(reports.owed(Some(&tid(3)), any), vec![]);
        reports.set_outer(true);
        assert_eq!(reports.owed(Some(&tid(3)), any), vec![(tid(3), Gained)]);
        // Leaving the session.
        assert_eq!(reports.owed(None, any), vec![(tid(3), Lost)]);
        assert_eq!(reports.owed(None, any), vec![]);

        // No stream yet: nothing now, focus-in once it can be carried.
        assert_eq!(reports.owed(Some(&tid(4)), |_| false), vec![]);
        assert_eq!(reports.owed(Some(&tid(4)), any), vec![(tid(4), Gained)]);
    }
}
