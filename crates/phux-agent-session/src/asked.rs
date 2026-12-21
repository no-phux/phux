//! The `agent.asked` ladder: which source may say a pane waits on
//! a human, and what subscribers see.
//!
//! Every source funnels through one [`AskedDetector`], which ranks sources
//! (`AskedSource::priority`), coalesces repeats, and returns the
//! [`AskedTransition`] to broadcast. Retraction is per-source: a source
//! takes back only what it asserted.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use phux_core::ids::ResourceId;
use phux_protocol::wire::frame::AgentEvent;
use serde::{Deserialize, Serialize};

/// Where a pending-question report came from, ordered by authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskedSource {
    /// Passive screen evidence. Advisory only: it fills the gap when nothing
    /// explicit is available and must never outrank an explicit source.
    #[allow(
        dead_code,
        reason = "passive scrape source lands after the detector core"
    )]
    Scrape,
    /// The `phux-ask` title sentinel: explicit, so it outranks a scrape, but
    /// yields to a hook that owns the question's lifecycle.
    Sentinel,
    /// An opt-in agent integration reporting through `REPORT_ASKED`. It owns
    /// identity and lifecycle, so it is authoritative.
    Hook,
    /// A live `AgentSession` child's `ask` (or permission/elicitation
    /// notification) record: top of the ladder, like
    /// [`crate::state::EvidenceSource::Stream`].
    Stream,
}

impl AskedSource {
    /// Rank within the ladder: higher wins. A report from a lower-ranked
    /// source is ignored while a higher-ranked one holds the pane.
    #[must_use]
    pub(crate) const fn priority(self) -> u8 {
        match self {
            Self::Scrape => 0,
            Self::Sentinel => 1,
            Self::Hook => 2,
            Self::Stream => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedPayload {
    pub id: String,
    pub question: String,
    pub suggestions: Vec<String>,
    pub elapsed_seconds: Option<u64>,
    /// A document resource to open to answer. Absent from blobs written
    /// before it existed.
    #[serde(default)]
    pub resource: Option<phux_protocol::ids::ResourceId>,
}

impl AskedPayload {
    #[must_use]
    pub fn into_event(self) -> AgentEvent {
        AgentEvent::Asked {
            id: self.id,
            question: self.question,
            suggestions: self.suggestions,
            elapsed_seconds: self.elapsed_seconds,
            resource: self.resource,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskedTransition {
    Entered(AskedPayload),
    Updated(AskedPayload),
    Ignored,
}

impl AskedTransition {
    #[must_use]
    pub fn emit_payload(self) -> Option<AskedPayload> {
        match self {
            Self::Entered(payload) | Self::Updated(payload) => Some(payload),
            Self::Ignored => None,
        }
    }
}

/// One pane's open question and who holds it. Serialized in the upgrade
/// blob, so its field names are that format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedState {
    /// The source that may retract it.
    pub source: AskedSource,
    /// The question.
    pub payload: AskedPayload,
}

#[derive(Debug, Default)]
pub struct AskedDetector {
    states: HashMap<ResourceId, AskedState>,
}

impl AskedDetector {
    /// Record that `source` sees `terminal` waiting on a human.
    ///
    /// A lower-ranked source cannot displace a higher one; the same question
    /// is not a new event (but ownership moves to a higher-ranked reporter,
    /// so a hook can later retract it); anything else replaces and emits.
    pub fn report(
        &mut self,
        terminal: ResourceId,
        source: AskedSource,
        payload: AskedPayload,
    ) -> AskedTransition {
        match self.states.entry(terminal) {
            Entry::Occupied(mut slot) => {
                let existing = slot.get_mut();
                if existing.source.priority() > source.priority() {
                    return AskedTransition::Ignored;
                }
                existing.source = source;
                if existing.payload == payload {
                    return AskedTransition::Ignored;
                }
                existing.payload = payload.clone();
                AskedTransition::Updated(payload)
            }
            Entry::Vacant(slot) => {
                slot.insert(AskedState {
                    source,
                    payload: payload.clone(),
                });
                AskedTransition::Entered(payload)
            }
        }
    }

    /// Take back `source`'s own question, if any. Emits nothing, but a
    /// re-asked identical question is then a new ask.
    pub fn retract(&mut self, terminal: ResourceId, source: AskedSource) -> Option<AskedPayload> {
        match self.states.entry(terminal) {
            Entry::Occupied(slot) if slot.get().source == source => Some(slot.remove().payload),
            _ => None,
        }
    }

    pub fn clear_terminal(&mut self, terminal: ResourceId) -> Option<AskedPayload> {
        self.states.remove(&terminal).map(|state| state.payload)
    }

    /// Whether any source holds a question on `terminal` (the
    /// `phux.agent.asked/v1` flag).
    #[must_use]
    pub fn is_pending(&self, terminal: ResourceId) -> bool {
        self.states.contains_key(&terminal)
    }

    /// Current per-pane evidence, including which source produced it.
    #[must_use]
    pub fn observation(&self, terminal: ResourceId) -> Option<&AskedState> {
        self.states.get(&terminal)
    }

    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn current(&self, terminal: ResourceId) -> Option<&AskedPayload> {
        self.states.get(&terminal).map(|state| &state.payload)
    }
}

#[cfg(test)]
mod tests {
    use phux_core::ids::ResourceId;

    use super::{AskedDetector, AskedPayload, AskedSource, AskedTransition};

    #[derive(Debug, PartialEq, Eq)]
    enum Step {
        Entered,
        Updated,
        Ignored,
    }

    /// Report `id`/`question` from `source` on the default terminal.
    fn report(detector: &mut AskedDetector, source: AskedSource, id: &str, question: &str) -> Step {
        match detector.report(ResourceId::default(), source, payload(id, question)) {
            AskedTransition::Entered(_) => Step::Entered,
            AskedTransition::Updated(_) => Step::Updated,
            AskedTransition::Ignored => Step::Ignored,
        }
    }

    fn payload(id: &str, question: &str) -> AskedPayload {
        AskedPayload {
            id: id.to_owned(),
            question: question.to_owned(),
            suggestions: vec!["yes".to_owned(), "no".to_owned()],
            elapsed_seconds: None,
            resource: None,
        }
    }

    /// The full ladder in one pass: each rung displaces the one below it and
    /// none of them can be displaced from below.
    #[test]
    fn each_rung_outranks_the_one_below_it() {
        let terminal = ResourceId::default();
        let mut detector = AskedDetector::default();
        assert_eq!(
            report(&mut detector, AskedSource::Scrape, "s", "Continue?"),
            Step::Entered
        );
        assert_eq!(
            report(&mut detector, AskedSource::Sentinel, "t", "Deploy?"),
            Step::Updated,
            "an explicit sentinel outranks passive screen evidence"
        );
        assert_eq!(
            report(&mut detector, AskedSource::Scrape, "s2", "Continue?"),
            Step::Ignored,
            "and the scrape cannot take the pane back"
        );
        assert_eq!(
            report(&mut detector, AskedSource::Hook, "h", "Approve?"),
            Step::Updated,
            "a hook outranks the sentinel"
        );
        assert_eq!(
            report(&mut detector, AskedSource::Sentinel, "t2", "Deploy?"),
            Step::Ignored,
            "and the sentinel cannot take the pane back"
        );
        assert_eq!(
            report(&mut detector, AskedSource::Stream, "s", "Deploy?"),
            Step::Updated,
            "a record on the agent's own stream outranks its hook call"
        );
        assert_eq!(
            report(&mut detector, AskedSource::Hook, "h2", "Approve?"),
            Step::Ignored,
            "and the hook cannot take the pane back"
        );
        assert_eq!(detector.current(terminal).unwrap().id, "s");
    }

    /// A re-observed title does not re-fire; a changed one does.
    #[test]
    fn a_re_asserted_sentinel_is_silent_and_a_changed_one_is_not() {
        let terminal = ResourceId::default();
        let mut detector = AskedDetector::default();
        assert_eq!(
            report(&mut detector, AskedSource::Sentinel, "q1", "Deploy?"),
            Step::Entered
        );
        assert_eq!(
            report(&mut detector, AskedSource::Sentinel, "q1", "Deploy?"),
            Step::Ignored,
            "the identical marker again is one ask, not two"
        );
        assert_eq!(
            report(&mut detector, AskedSource::Sentinel, "q2", "Ship it?"),
            Step::Updated
        );
        assert_eq!(detector.current(terminal).unwrap().id, "q2");
    }

    /// Sentinel and hook for one question: one event, owned by the hook.
    #[test]
    fn the_same_ask_from_sentinel_then_hook_fires_once() {
        let terminal = ResourceId::default();
        let mut detector = AskedDetector::default();
        assert_eq!(
            report(&mut detector, AskedSource::Sentinel, "q1", "Deploy?"),
            Step::Entered
        );
        assert_eq!(
            report(&mut detector, AskedSource::Hook, "q1", "Deploy?"),
            Step::Ignored,
            "the hook is vouching for the ask already on the wire, not a new one"
        );
        assert_eq!(
            detector.retract(terminal, AskedSource::Sentinel),
            None,
            "the sentinel no longer owns it, so its marker clearing must not \
             drop a question the hook is standing behind",
        );
        assert!(detector.current(terminal).is_some());
        assert!(
            detector.retract(terminal, AskedSource::Hook).is_some(),
            "the hook owns it and can take it back"
        );
    }

    /// A sentinel that clears and returns with the same question fires again.
    #[test]
    fn a_sentinel_that_clears_and_returns_fires_again() {
        let terminal = ResourceId::default();
        let mut detector = AskedDetector::default();
        assert_eq!(
            report(&mut detector, AskedSource::Sentinel, "q1", "Deploy?"),
            Step::Entered
        );
        assert_eq!(
            detector
                .retract(terminal, AskedSource::Sentinel)
                .unwrap()
                .id,
            "q1"
        );
        assert!(detector.current(terminal).is_none());
        assert_eq!(
            report(&mut detector, AskedSource::Sentinel, "q1", "Deploy?"),
            Step::Entered
        );
    }
}
