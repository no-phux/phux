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

/// What came of waiting for the state of one agent.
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

/// What came of waiting for the state of any of several agents.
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

    use super::*;

    fn state_record(state: AgentMetaState) -> AgentRecord {
        AgentRecord {
            name: "reviewer".to_owned(),
            state,
            ..AgentRecord::default()
        }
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
}
