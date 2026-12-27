//! Retry executor evidence and intended retirement, never execution or teardown.
//! One entry per extant execution or dormant record bounds retained work.
//! Undurable evidence and retirement intent can still be lost on a hard crash.
use super::{InstanceId, Outcome, ProcIdentity, ResourceKey, ServerState};

#[cfg(test)]
mod tests;

/// The execution a producer owns, captured before handing work to its engine.
/// Numeric live handles are deliberately not accepted as completion evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ActivationToken {
    /// Stable organization resource identity.
    pub resource: ResourceKey,
    /// Exact execution of that resource.
    pub activation: phux_core::ActivationId,
    /// Server run that admitted the execution.
    pub instance: InstanceId,
}

#[derive(Debug, Clone, Copy)]
struct StartedReport {
    proc: Option<ProcIdentity>,
}

#[derive(Debug)]
pub(super) struct PendingActivation {
    resource: ResourceKey,
    execution: Option<(phux_core::ActivationId, InstanceId)>,
    start: Option<StartedReport>,
    end: Option<(Outcome, bool, Option<phux_core::LaunchDiagnostic>)>,
    lost: bool,
    retire: bool,
}

impl ServerState {
    /// Zero the test-only executor persistence counter.
    #[cfg(test)]
    pub(crate) const fn reset_executor_persist_attempts(&mut self) {
        self.org.persist_attempts = 0;
    }

    /// How many times this server has offered executor evidence to the store.
    #[cfg(test)]
    pub(crate) const fn executor_persist_attempts(&self) -> u64 {
        self.org.persist_attempts
    }
}
