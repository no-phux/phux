//! Per-resource agent ledgers, shared by the apps that host agents: the
//! pending-question detector (ADR-0046 §D), keyed by core id, and the
//! `phux.agent/v1` record arbiter (§E), keyed by wire id. They live in an
//! app slot of [`ServerState`], which drops both when a resource is reaped.

use std::sync::LazyLock;

use phux_core::ids::ResourceId;
use phux_protocol::ids::ResourceId as WireResourceId;

use phux_agent_session::asked::{
    AskedDetector, AskedPayload, AskedSource, AskedState, AskedTransition,
};
use phux_agent_session::state::AgentRecordArbiter;

use crate::state::{AppSlot, ServerState};

/// Both per-resource agent ledgers.
#[derive(Debug, Default)]
struct AgentState {
    /// Resources with an agent waiting on a human (`phux.agent.asked/v1`).
    asked: AskedDetector,
    /// Ownership of each resource's `phux.agent/v1` record.
    records: AgentRecordArbiter,
}

impl AppSlot for AgentState {
    fn forget_resource(&mut self, resource: ResourceId, wire: Option<&WireResourceId>) {
        self.asked.clear_terminal(resource);
        // A recycled wire id must not inherit a stale declaration.
        if let Some(wire) = wire {
            self.records.forget(wire);
        }
    }
}

/// The arbiter before any record had an owner.
static NO_RECORDS: LazyLock<AgentRecordArbiter> = LazyLock::new(AgentRecordArbiter::default);

impl ServerState {
    pub(crate) fn report_agent_asked(
        &mut self,
        terminal: ResourceId,
        source: AskedSource,
        mut payload: AskedPayload,
    ) -> AskedTransition {
        // Every source comes through here, so no client is offered less than it sends.
        payload.suggestions = phux_protocol::text::plain_answers(payload.suggestions);
        self.app_slot_mut::<AgentState>()
            .asked
            .report(terminal, source, payload)
    }

    /// Report a question from an `AgentSession` child's stream (ADR-0103 §5),
    /// named so callers cannot pass the wrong source.
    pub(crate) fn report_stream_ask(
        &mut self,
        terminal: ResourceId,
        payload: AskedPayload,
    ) -> AskedTransition {
        self.report_agent_asked(terminal, AskedSource::Stream, payload)
    }

    /// Retract `source`'s question for `terminal` (only its own). A phone
    /// is pushed the next ask on the pane even if it reuses the id.
    pub(crate) fn retract_agent_asked(
        &mut self,
        terminal: ResourceId,
        source: AskedSource,
    ) -> Option<AskedPayload> {
        let retracted = self
            .app_slot_mut::<AgentState>()
            .asked
            .retract(terminal, source);
        if retracted.is_some()
            && let Some(pane) = self.idspace.resource_wire(terminal).cloned()
        {
            self.push_grants_mut().forget_pane(&pane);
        }
        retracted
    }

    /// The pane's agent record moves from `before` to `after` (`None`: the
    /// record is cleared). A hook's question has no retraction of its own (an
    /// integration may ask with fixed text and no id), so its agent moving on
    /// to `working`, `done` or `unknown`, or its record clearing, answers it:
    /// the asked flag clears and the same question asked again is a new ask.
    pub(crate) fn retract_hook_ask_on_record(
        &mut self,
        pane: &WireResourceId,
        before: Option<&[u8]>,
        after: Option<&[u8]>,
    ) {
        use phux_agent_session::state::stored_state;
        let to = after.and_then(|after| stored_state(Some(after)));
        if to == stored_state(before) || matches!(to.as_deref(), Some("blocked" | "idle")) {
            return;
        }
        let Some(terminal) = self.idspace.resource_from_wire(pane) else {
            return;
        };
        if self
            .retract_agent_asked(terminal, AskedSource::Hook)
            .is_some()
        {
            crate::hub::metadata_mirror::publish_asked_flag(
                self,
                pane,
                self.agent_is_asked(terminal),
            );
        }
    }

    /// The question `terminal`'s agent is currently waiting on, if any.
    #[cfg(test)]
    pub(crate) fn current_agent_asked(&self, terminal: ResourceId) -> Option<&AskedPayload> {
        self.app_slot::<AgentState>()?.asked.current(terminal)
    }

    pub(crate) fn asked_observation(&self, terminal: ResourceId) -> Option<&AskedState> {
        self.app_slot::<AgentState>()?.asked.observation(terminal)
    }

    /// Whether any ask source still holds on `terminal` (ADR-0136).
    pub(crate) fn agent_is_asked(&self, terminal: ResourceId) -> bool {
        self.app_slot::<AgentState>()
            .is_some_and(|agent| agent.asked.is_pending(terminal))
    }

    /// Read the `phux.agent/v1` record arbiter (ADR-0046 §E).
    pub(crate) fn agent_records(&self) -> &AgentRecordArbiter {
        self.app_slot::<AgentState>()
            .map_or(&*NO_RECORDS, |agent| &agent.records)
    }

    /// Mutate the `phux.agent/v1` record arbiter (ADR-0046 §E).
    pub(crate) fn agent_records_mut(&mut self) -> &mut AgentRecordArbiter {
        &mut self.app_slot_mut::<AgentState>().records
    }
}
