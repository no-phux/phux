//! Edge-triggered wait on a pane's `phux.agent/v1` lifecycle record
//! (ADR-0076 point 5).
//!
//! Not a level read: `idle` is the detector's fail-safe fallthrough, equally
//! true of a finished agent and a crashed one, so a gate satisfied by the
//! level would pass on a corpse. The wait is satisfied only by an observed
//! transition *into* a target state: [`EdgeTracker::new`] seeds the baseline
//! without evaluating it, and a repeated level is never an edge.
//!
//! `METADATA_CHANGED` pushes are the low-latency half but lossy (dropped on
//! a full mailbox, edge-filtered detector), so a `GET_METADATA` poll floor
//! feeds the same tracker to recover missed edges. The subscription is
//! registered before the baseline read on the same connection, and frames
//! interleaved ahead of the answer are folded in, so no transition slips
//! through the gap.

use phux_protocol::ids::ResourceId;

use crate::agent_meta::{AgentMetaState, AgentRecord};

/// The default `--until` set: the three states a turn can end in.
pub const DEFAULT_UNTIL: &[AgentMetaState] = &[
    AgentMetaState::Idle,
    AgentMetaState::Blocked,
    AgentMetaState::Done,
];

/// Parse one `--until` word. `unknown` is not spellable: it is a departure
/// (and the decode of any newer word), not a state to wait for.
#[must_use]
pub fn parse_until(word: &str) -> Option<AgentMetaState> {
    AgentMetaState::from_word(word).filter(|state| *state != AgentMetaState::Unknown)
}

/// How the agent left, when it left rather than settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepartureReason {
    /// The record was deleted or stopped parsing as one.
    Tombstone,
    /// The record's state withdrew to `unknown` (cleared, or a newer word).
    WithdrewToUnknown,
}

impl DepartureReason {
    /// A one-clause explanation for a CLI diagnostic.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tombstone => "the phux.agent/v1 record was deleted",
            Self::WithdrewToUnknown => "the record's state withdrew to unknown",
        }
    }
}

/// What one observation of the record means for a wait in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// No state change, or a change into an untargeted state.
    Pending,
    /// An observed transition into a target state: the only success.
    Satisfied {
        /// The state held before this observation.
        from: AgentMetaState,
        /// The state observed now.
        to: AgentMetaState,
    },
    /// The agent went away mid-wait: neither success nor timeout.
    Departed {
        /// The state held before it went away.
        from: AgentMetaState,
        /// How it went away.
        reason: DepartureReason,
    },
}

/// Which half of the wait learned of an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeSource {
    /// A server-pushed `METADATA_CHANGED`.
    Push,
    /// The `GET_METADATA` poll floor, recovering a missed edge.
    Poll,
}

impl EdgeSource {
    /// The wire-facing word for this source.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Push => "push",
            Self::Poll => "poll",
        }
    }
}

/// The transition that satisfied a wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservedEdge {
    /// The state held before the transition.
    pub from: AgentMetaState,
    /// The state transitioned into — always a member of the target set.
    pub to: AgentMetaState,
    /// Which half of the wait observed it.
    pub via: EdgeSource,
}

/// Tracks the observation sequence and decides, per observation, whether the
/// wait is satisfied (kept sync so the predicate is unit-testable).
#[derive(Debug)]
pub struct EdgeTracker {
    targets: Vec<AgentMetaState>,
    baseline: AgentMetaState,
    last: AgentMetaState,
    edges: u32,
}

impl EdgeTracker {
    /// Seed a tracker with the pre-wait `baseline` level, which is recorded
    /// and never evaluated (the corpse rule).
    #[must_use]
    pub fn new(baseline: AgentMetaState, targets: &[AgentMetaState]) -> Self {
        Self {
            targets: targets.to_vec(),
            baseline,
            last: baseline,
            edges: 0,
        }
    }

    /// Fold one observation into the wait; `None` (record gone) is a
    /// departure, never a completion.
    pub fn observe(&mut self, record: Option<&AgentRecord>) -> Verdict {
        let Some(record) = record else {
            return Verdict::Departed {
                from: self.last,
                reason: DepartureReason::Tombstone,
            };
        };
        let next = record.state;
        if next == self.last {
            return Verdict::Pending;
        }
        let from = self.last;
        self.last = next;
        self.edges = self.edges.saturating_add(1);
        if next == AgentMetaState::Unknown {
            return Verdict::Departed {
                from,
                reason: DepartureReason::WithdrewToUnknown,
            };
        }
        if self.targets.contains(&next) {
            Verdict::Satisfied { from, to: next }
        } else {
            Verdict::Pending
        }
    }

    /// The pre-wait level this tracker was seeded with.
    #[must_use]
    pub const fn baseline(&self) -> AgentMetaState {
        self.baseline
    }

    /// The most recent state observed.
    #[must_use]
    pub const fn last(&self) -> AgentMetaState {
        self.last
    }

    /// How many state changes have been observed.
    #[must_use]
    pub const fn edges(&self) -> u32 {
        self.edges
    }
}

/// The outcome of one [`wait_for_agent_state`] call.
#[derive(Debug, Clone)]
pub struct AgentWaitResult {
    /// The transition that satisfied the wait, or `None` if the deadline
    /// elapsed first.
    pub edge: Option<ObservedEdge>,
    /// The level read before the wait began — recorded, never evaluated.
    pub baseline: AgentMetaState,
    /// The most recent state observed.
    pub last: AgentMetaState,
    /// The most recent record observed, carrying the agent's declared
    /// identity.
    pub record: Option<AgentRecord>,
    /// How many state changes were observed in total.
    pub edges: u32,
    /// `GET_METADATA` poll-floor reads performed (excluding the baseline).
    pub polls: u32,
    /// `METADATA_CHANGED` frames received.
    pub pushes: u32,
}

impl AgentWaitResult {
    /// Whether the wait was satisfied by an observed transition.
    #[must_use]
    pub const fn satisfied(&self) -> bool {
        self.edge.is_some()
    }
}

/// The first fleet member observed transitioning into a requested state.
#[derive(Debug, Clone)]
pub struct FleetAgentMatch {
    /// The local Terminal whose agent transitioned.
    pub terminal: ResourceId,
    /// The level held when this Terminal first entered the fleet wait.
    pub baseline: AgentMetaState,
    /// The transition that satisfied the wait.
    pub edge: ObservedEdge,
    /// The agent record observed on the far side of the transition.
    pub record: AgentRecord,
}

/// The outcome of one [`wait_for_any_agent_state`] call.
#[derive(Debug, Clone)]
pub struct FleetAgentWaitResult {
    /// The first matching transition, or `None` when the deadline elapsed.
    pub matched: Option<FleetAgentMatch>,
    /// Agent records still tracked when the wait ended.
    pub agents: usize,
    /// State transitions observed across all tracked agents.
    pub edges: u32,
    /// Poll-floor record reads performed.
    pub polls: u32,
    /// `METADATA_CHANGED` records received.
    pub pushes: u32,
}

impl FleetAgentWaitResult {
    /// Whether an agent transitioned into the requested state.
    #[must_use]
    pub const fn satisfied(&self) -> bool {
        self.matched.is_some()
    }
}

#[cfg(test)]
mod tests {

    use tokio::net::UnixListener;

    use phux_protocol::ids::{SessionId, WindowId};
    use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};

    use crate::testkit::{EndOfScript, ScriptSpec, ScriptedServer, spawn_serve_every};

    use super::*;

    fn record(state: &str) -> Vec<u8> {
        format!(r#"{{"name":"reviewer","kind":"claude","state":"{state}"}}"#).into_bytes()
    }

    fn changed(pane: &ResourceId, value: Option<Vec<u8>>) -> FrameKind {
        FrameKind::MetadataChanged {
            scope: Scope::Resource(pane.clone()),
            key: RESOURCE_AGENT_KEY.to_owned(),
            value,
            actor: None,
        }
    }

    fn state_record(state: AgentMetaState) -> AgentRecord {
        AgentRecord {
            name: "reviewer".to_owned(),
            state,
            ..AgentRecord::default()
        }
    }

    fn fleet_snapshot(terminals: &[ResourceId]) -> SessionSnapshot {
        SessionSnapshot::new(
            SessionId::new(1),
            WindowId::new(1),
            terminals.first().cloned().unwrap_or_default(),
        )
        .with_resources(
            terminals
                .iter()
                .cloned()
                .map(|terminal| ResourceInfo::new(terminal, WindowId::new(1), 80, 24))
                .collect(),
        )
    }

    /// Drive `wait_for_agent_state` against the scripted server: `level`
    /// answers every `GET_METADATA`; `pushes` go to the first connection.
    /// Each connection gets its own task, since the subscribed one lives as
    /// long as the wait while the poll floor dials fresh ones.
    async fn drive(
        level: Option<Vec<u8>>,
        pushes: Vec<FrameKind>,
        targets: &[AgentMetaState],
        timeout: Duration,
    ) -> Result<AgentWaitResult, AgentWaitError> {
        let pane = ResourceId::local(7);
        let dir = tempfile::tempdir().expect("temp dir");
        let socket = dir.path().join("phux.sock");
        let listener = UnixListener::bind(&socket).expect("bind scripted server");
        let server = tokio::spawn(async move {
            let mut first = true;
            loop {
                let (stream, _) = listener.accept().await.expect("accept scripted client");
                let level = level.clone();
                let mut spec = ScriptSpec::new().metadata(move |_scope, key| {
                    if key == RESOURCE_AGENT_KEY {
                        level.clone()
                    } else {
                        None
                    }
                });
                if first {
                    spec = spec.extend(pushes.clone());
                    first = false;
                }
                // Stay up: the corpse test needs a live server answering idle.
                let spec = spec.end(EndOfScript::ServeUntilDetach);
                tokio::spawn(async move {
                    ScriptedServer::on_stream(stream, spec).run().await;
                });
            }
        });
        let outcome = wait_for_agent_state(
            &socket,
            &pane,
            targets,
            Some(timeout),
            Duration::from_millis(30),
        )
        .await;
        server.abort();
        outcome
    }

    /// Feed `tracker` a record in `state`.
    fn see(tracker: &mut EdgeTracker, state: AgentMetaState) -> Verdict {
        tracker.observe(Some(&state_record(state)))
    }

    const fn satisfied(from: AgentMetaState, to: AgentMetaState) -> Verdict {
        Verdict::Satisfied { from, to }
    }

    /// An already-blocked pane must still transition to satisfy `blocked`.
    #[test]
    fn an_already_blocked_baseline_needs_a_transition_too() {
        use AgentMetaState::{Blocked, Working};
        let mut tracker = EdgeTracker::new(Blocked, &[Blocked]);
        assert_eq!(see(&mut tracker, Blocked), Verdict::Pending);
        assert_eq!(see(&mut tracker, Working), Verdict::Pending);
        assert_eq!(see(&mut tracker, Blocked), satisfied(Working, Blocked));
    }

    /// A transition into a state nobody asked for keeps the wait open, and
    /// re-arms the edge: the next transition is measured from there.
    #[test]
    fn an_untargeted_transition_advances_the_baseline_without_satisfying() {
        use AgentMetaState::{Done, Idle, Working};
        let mut tracker = EdgeTracker::new(Idle, &[Done]);
        assert_eq!(see(&mut tracker, Working), Verdict::Pending);
        assert_eq!(tracker.last(), Working);
        assert_eq!(see(&mut tracker, Done), satisfied(Working, Done));
    }

    /// A tombstone or a withdrawal to `unknown` is a departure, never a
    /// completion.
    #[test]
    fn a_tombstone_or_withdrawal_is_a_departure_not_a_completion() {
        for (observed, reason) in [
            (None, DepartureReason::Tombstone),
            (
                Some(state_record(AgentMetaState::Unknown)),
                DepartureReason::WithdrewToUnknown,
            ),
        ] {
            let mut tracker = EdgeTracker::new(AgentMetaState::Working, DEFAULT_UNTIL);
            assert_eq!(
                tracker.observe(observed.as_ref()),
                Verdict::Departed {
                    from: AgentMetaState::Working,
                    reason,
                }
            );
        }
    }

    #[test]
    fn until_vocabulary_excludes_unknown_and_newer_words() {
        assert_eq!(parse_until("working"), Some(AgentMetaState::Working));
        for word in ["unknown", "hibernating", ""] {
            assert_eq!(parse_until(word), None, "{word}");
        }
    }

    /// An interleaved `METADATA_CHANGED` for another key, another scope, or
    /// another Terminal is not one of ours.
    #[test]
    fn interleaved_frames_are_filtered_to_this_terminals_agent_key() {
        let pane = ResourceId::local(7);
        let other = ResourceId::local(8);
        assert!(record_from_frame(&changed(&pane, Some(record("idle"))), &pane).is_some());
        assert!(record_from_frame(&changed(&other, Some(record("idle"))), &pane).is_none());
        assert!(
            record_from_frame(
                &FrameKind::MetadataChanged {
                    scope: Scope::Resource(pane.clone()),
                    key: "phux.tags/v1".to_owned(),
                    value: Some(record("idle")),
                    actor: None,
                },
                &pane,
            )
            .is_none()
        );
        // A tombstone for our key IS one of ours, carrying `None`.
        assert_eq!(record_from_frame(&changed(&pane, None), &pane), Some(None));
    }

    /// The corpse case end to end: a pane answering `idle` on every read and
    /// never changing times out rather than succeeding.
    #[tokio::test]
    async fn a_live_pane_resting_at_idle_times_out_rather_than_succeeding() {
        let outcome = drive(
            Some(record("idle")),
            Vec::new(),
            &[AgentMetaState::Idle],
            Duration::from_millis(250),
        )
        .await
        .expect("a resting pane is a timeout, not an error");
        assert!(
            !outcome.satisfied(),
            "a level read of idle must never satisfy a completion gate: {outcome:?}"
        );
        assert_eq!(outcome.baseline, AgentMetaState::Idle);
        assert_eq!(outcome.last, AgentMetaState::Idle);
        assert_eq!(outcome.edges, 0);
    }

    /// An observed `working -> blocked` transition satisfies the wait, naming
    /// the edge, its source, and the record's identity.
    #[tokio::test]
    async fn an_observed_transition_satisfies_the_wait_end_to_end() {
        let pane = ResourceId::local(7);
        let outcome = drive(
            Some(record("blocked")),
            vec![
                changed(&pane, Some(record("working"))),
                changed(&pane, Some(record("blocked"))),
            ],
            &[AgentMetaState::Blocked],
            Duration::from_millis(2_000),
        )
        .await
        .expect("an observed transition is a success");

        assert!(outcome.satisfied(), "{outcome:?}");
        let edge = outcome.edge.expect("a satisfied wait carries its edge");
        assert_eq!(edge.from, AgentMetaState::Working);
        assert_eq!(edge.to, AgentMetaState::Blocked);
        assert_eq!(edge.via, EdgeSource::Push);
        assert_eq!(
            outcome
                .record
                .expect("a satisfied wait carries a record")
                .name,
            "reviewer"
        );
    }

    /// A record that goes away mid-wait ends it with a typed departure.
    #[tokio::test]
    async fn a_tombstone_mid_wait_is_a_typed_departure_end_to_end() {
        let pane = ResourceId::local(7);
        let outcome = drive(
            Some(record("working")),
            vec![
                changed(&pane, Some(record("working"))),
                changed(&pane, None),
            ],
            DEFAULT_UNTIL,
            Duration::from_millis(2_000),
        )
        .await;
        assert!(
            matches!(
                outcome,
                Err(AgentWaitError::Departed {
                    reason: DepartureReason::Tombstone,
                    ..
                })
            ),
            "got {outcome:?}"
        );
    }

    /// A pane with no record is refused up front.
    #[tokio::test]
    async fn an_absent_record_is_refused_immediately() {
        let outcome = drive(
            None,
            Vec::new(),
            DEFAULT_UNTIL,
            Duration::from_millis(2_000),
        )
        .await;
        assert!(
            matches!(outcome, Err(AgentWaitError::NoRecord)),
            "got {outcome:?}"
        );
    }

    #[test]
    fn fleet_tracking_is_per_agent_filters_states_and_ignores_stale_levels() {
        let first = ResourceId::local(7);
        let second = ResourceId::local(8);
        let mut fleet = FleetTrackers::new(&[AgentMetaState::Blocked]);
        let mut see = |terminal: &ResourceId, state, via| {
            fleet.observe(terminal.clone(), Some(state_record(state)), via)
        };
        // An already-blocked baseline is a stale level; an untargeted
        // transition advances only that agent's tracker.
        assert!(see(&first, AgentMetaState::Blocked, None).is_none());
        assert!(see(&second, AgentMetaState::Working, None).is_none());
        assert!(see(&second, AgentMetaState::Idle, Some(EdgeSource::Push)).is_none());
        let matched = see(&second, AgentMetaState::Blocked, Some(EdgeSource::Push))
            .expect("the second agent's transition matches");
        assert_eq!(matched.terminal, second);
        assert_eq!(matched.edge.from, AgentMetaState::Idle);
        assert_eq!(matched.edge.to, AgentMetaState::Blocked);
        assert_eq!(fleet.agents.len(), 2);

        assert!(
            fleet
                .observe(first.clone(), None, Some(EdgeSource::Push))
                .is_none()
        );
        assert!(
            fleet.agents.contains_key(&second),
            "one departing agent must not terminate or erase its peers"
        );
        assert!(!fleet.agents.contains_key(&first));
    }

    #[tokio::test]
    async fn fleet_wait_returns_the_agent_that_transitions_not_the_first_baseline() {
        let first = ResourceId::local(7);
        let second = ResourceId::local(8);
        let snapshot = fleet_snapshot(&[first.clone(), second.clone()]);
        let dir = tempfile::tempdir().expect("temp dir");
        let socket = dir.path().join("phux.sock");
        let listener = UnixListener::bind(&socket).expect("bind scripted server");
        let pushed_second = second.clone();
        let spec = ScriptSpec::new()
            .state(snapshot)
            .metadata(|_scope, key| (key == RESOURCE_AGENT_KEY).then(|| record("working")))
            .push_after_subscribe(
                Scope::Resource(second.clone()),
                RESOURCE_AGENT_KEY,
                vec![
                    changed(&pushed_second, Some(record("working"))),
                    changed(&pushed_second, Some(record("blocked"))),
                ],
            )
            .end(EndOfScript::ServeUntilDetach);
        let server = tokio::spawn(async move { ScriptedServer::accept(&listener, spec).await });

        let result = wait_for_any_agent_state(
            &socket,
            &[AgentMetaState::Blocked],
            Some(Duration::from_secs(2)),
            Duration::from_millis(30),
        )
        .await
        .expect("fleet transition");
        let matched = result.matched.expect("wait was satisfied");
        assert_eq!(matched.terminal, second);
        assert_eq!(matched.edge.from, AgentMetaState::Working);
        assert_eq!(matched.edge.to, AgentMetaState::Blocked);
        assert_eq!(matched.edge.via, EdgeSource::Push);
        server.await.expect("scripted server task");
    }

    #[tokio::test]
    async fn fleet_wait_times_out_when_multiple_agents_hold_stale_target_levels() {
        let terminals = vec![ResourceId::local(7), ResourceId::local(8)];
        let snapshot = fleet_snapshot(&terminals);
        let dir = tempfile::tempdir().expect("temp dir");
        let (socket, server) = spawn_serve_every(dir.path(), move || {
            ScriptSpec::new()
                .state(snapshot.clone())
                .metadata(|_scope, key| (key == RESOURCE_AGENT_KEY).then(|| record("blocked")))
                .end(EndOfScript::ServeUntilDetach)
        });

        let result = wait_for_any_agent_state(
            &socket,
            &[AgentMetaState::Blocked],
            Some(Duration::from_millis(180)),
            Duration::from_millis(30),
        )
        .await
        .expect("stale levels time out cleanly");
        assert!(!result.satisfied());
        assert_eq!(result.agents, 2);
        assert_eq!(result.edges, 0);
        assert!(result.polls >= 2, "the convergence floor ran: {result:?}");
        server.abort();
    }

    #[tokio::test]
    async fn fleet_wait_reports_disconnect_during_initial_enumeration() {
        let dir = tempfile::tempdir().expect("temp dir");
        let socket = dir.path().join("phux.sock");
        let listener = UnixListener::bind(&socket).expect("bind scripted server");
        let server = tokio::spawn(async move {
            ScriptedServer::accept(
                &listener,
                ScriptSpec::new()
                    .push(FrameKind::Event {
                        terminal: None,
                        event: phux_protocol::wire::frame::AgentEvent::Bell,
                        stamp: None,
                    })
                    .end(EndOfScript::HangUp),
            )
            .await
        });
        let outcome = wait_for_any_agent_state(
            &socket,
            DEFAULT_UNTIL,
            Some(Duration::from_secs(1)),
            Duration::from_millis(20),
        )
        .await;
        assert!(
            matches!(
                outcome,
                Err(AgentWaitError::Transport(AttachError::Disconnected))
            ),
            "got {outcome:?}"
        );
        server.await.expect("scripted server task");
    }
}
