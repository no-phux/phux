//! Constructing the detector, injecting hook and stream evidence, and its cadence.

use std::rc::Rc;
use std::time::{Duration, Instant};

use super::rules::RuleSet;

use super::identity::KernelIdentity;
use super::{
    AgentDetector, AgentReport, Cadence, DetectedState, Edge, Held, TICK_CONFIRMING,
    TICK_IDENTIFIED, TICK_UNIDENTIFIED,
};

impl AgentDetector {
    /// Inject hook evidence. The actor marks the grid dirty afterwards, so the
    /// next detector tick re-evaluates screen evidence and may supersede it.
    /// If it `holds`, it stands as [`Held`] says, and to say the same again is
    /// passed on too: somebody may have given it more to do since.
    pub(crate) fn report_hook_state(
        &mut self,
        state: DetectedState,
        holds: bool,
        now: Instant,
    ) -> Option<AgentReport> {
        self.held = if holds { Held::by(state) } else { Held::No };
        if !phux_agent_session::state::EvidenceSource::Hook.outranks(self.published_source) {
            // A live stream carries the same facts in order; keep the hook
            // pending for when the stream retracts.
            self.pending_hook = Some((state, now));
            return None;
        }
        if self.identified.is_some() {
            self.published_source = phux_agent_session::state::EvidenceSource::Hook;
        }
        let again = self.published.clone().filter(|r| holds && r.state == state);
        self.publish_evidence(state, now).or(again)
    }

    /// Publish an `AgentSession` child's state at the `Stream` rank
    ///. `None` retracts: the rank drops and the next ordinary
    /// tick derives what is true.
    pub(crate) fn report_stream_state(
        &mut self,
        state: Option<DetectedState>,
        now: Instant,
    ) -> Option<AgentReport> {
        self.stream_state = state;
        self.held = Held::No;
        let Some(state) = state else {
            // Withdrawing a claim publishes nothing by itself.
            self.published_source = phux_agent_session::state::EvidenceSource::Screen;
            self.pending_idle = None;
            return None;
        };
        self.published_source = phux_agent_session::state::EvidenceSource::Stream;
        self.publish_evidence(state, now)
    }

    /// Publish out-of-band evidence for the identified pane, or hold it in
    /// the pending slot until identity resolves. A repeat publishes nothing.
    fn publish_evidence(&mut self, state: DetectedState, now: Instant) -> Option<AgentReport> {
        let Some(kind) = self.identified_kind().map(str::to_owned) else {
            self.pending_hook = Some((state, now));
            return None;
        };
        let report = AgentReport {
            name: self.manifest_name(&kind),
            kind,
            state,
        };
        self.pending_idle = None;
        self.current = Some(state);
        if self.published.as_ref() == Some(&report) {
            return None;
        }
        self.published = Some(report.clone());
        Some(report)
    }

    /// Build a detector; `now` anchors the identity acquire window.
    pub(crate) fn new(rules: Rc<RuleSet>, now: Instant) -> Self {
        Self {
            rules,
            identified: None,
            last_pgid: None,
            vacant_streak: 0,
            next_identify: now,
            started: now,
            published: None,
            pending_idle: None,
            current: None,
            occupant: Edge::default(),
            modes: phux_resource::proc_query::LineModes::default(),
            ran: phux_terminal_api::agent_detect::Ran::default(),
            ports: Edge::default(),
            ports_unanswered: 0,
            pending_hook: None,
            held: Held::No,
            published_source: phux_agent_session::state::EvidenceSource::Screen,
            live_session: None,
            live_session_held: false,
            stream_state: None,
            identity: Box::new(KernelIdentity),
        }
    }

    /// What a hook said is over. Whether it still stood.
    pub(crate) const fn let_go(&mut self) -> bool {
        !matches!(std::mem::replace(&mut self.held, Held::No), Held::No)
    }

    /// Somebody may have given it what it waited for, so a title counts again.
    pub(crate) const fn maybe_answered(&mut self) {
        if matches!(self.held, Held::Blocked) {
            self.held = Held::UntilARule;
        }
    }

    /// Forget what we last published because the store changed underneath
    /// (`SET_METADATA`/`DELETE_METADATA` on `phux.agent/v1`). Re-arms exactly
    /// one republish, so an idle agent's record comes back after a delete.
    pub(crate) fn invalidate_published(&mut self) {
        self.published = None;
    }

    /// Wire the live-`AgentSession`-child probe.
    pub(crate) fn set_live_session_probe(
        &mut self,
        probe: phux_terminal_api::agent_detect::LiveSessionProbe,
    ) {
        self.live_session = Some(probe);
    }

    /// Whether a live `AgentSession` child currently outranks the screen.
    /// Read every tick, never cached.
    pub(super) fn live_session_active(&self) -> bool {
        self.live_session.as_ref().is_some_and(|probe| probe())
    }

    /// Whether a screen derivation may publish while a live session exists.
    pub(super) const fn screen_may_publish(&self, derived: DetectedState, matched: bool) -> bool {
        let idle = matches!(derived, DetectedState::Idle);
        match self.stream_state {
            // Nothing asserted yet (or retracted): only `idle` may publish,
            // which also carries the identity for a session that has not
            // spoken.
            None => idle,
            // After `stop`, a positive idle may take over; the fail-safe
            // idle may not overwrite `done`.
            Some(DetectedState::Done) => idle && matched,
            // Still asserting `working`/`blocked`: the screen yields.
            Some(_) => false,
        }
    }

    /// Whether any manifest is loaded, so an agent can be identified at all
    /// (`PHUX_AGENT_DETECT=0` loads none).
    pub(crate) fn identifies_agents(&self) -> bool {
        !self.rules.is_empty()
    }

    /// The agent kind currently running, if any.
    pub(super) fn identified_kind(&self) -> Option<&str> {
        self.identified.as_ref().map(|agent| agent.kind.as_str())
    }

    /// The tick cadence the current state calls for: slow until an agent is
    /// identified, fast while a `working -> idle` hold is in flight.
    pub(super) const fn cadence(&self) -> Cadence {
        if self.identified.is_none() {
            Cadence::Unidentified
        } else if self.pending_idle.is_some() {
            Cadence::Confirming
        } else {
            Cadence::Identified
        }
    }

    /// The interval the actor should re-arm its detector timer at.
    pub(crate) const fn interval(&self) -> Duration {
        match self.cadence() {
            Cadence::Unidentified => TICK_UNIDENTIFIED,
            Cadence::Identified => TICK_IDENTIFIED,
            Cadence::Confirming => TICK_CONFIRMING,
        }
    }

    /// Whether this tick needs a grid read.
    ///
    /// Unidentified panes never scan; confirming ticks always do. Otherwise a
    /// clean grid is skipped whatever the state: evaluation is a pure
    /// function of title and lines, and both dirty the actor's flag. A
    /// freshly identified pane (`current == None`) must scan regardless.
    pub(crate) fn wants_screen(&self, terminal_dirty: bool) -> bool {
        if self.identified.is_none() {
            return false;
        }
        if self.cadence() == Cadence::Confirming {
            return true;
        }
        terminal_dirty || self.current.is_none()
    }
}
