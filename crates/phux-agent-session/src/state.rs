//! Which source of an agent's state is believed.

/// Where a claim about what an agent does came from, weakest first: ordered by
/// closeness to the agent's own knowledge, not by freshness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceSource {
    /// Derived from the screen by the rules.
    Screen,
    /// `REPORT_AGENT_STATE` from an integration: the agent speaking, but
    /// lossy and edge-triggered.
    Hook,
    /// The agent's record stream: sequenced, and gaps are detected.
    Stream,
}

impl EvidenceSource {
    /// Whether `self` may publish over `incumbent`. Reflexive: re-asserting
    /// one's own claim is a refresh.
    #[must_use]
    pub const fn outranks(self, incumbent: Self) -> bool {
        self as u8 >= incumbent as u8
    }
}
