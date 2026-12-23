//! Fold terminal detector reports into server-owned agent metadata and hooks.

use crate::hooks::HookEvent;
use crate::runtime::connections::metadata_subscriptions::broadcast_event;
use crate::state::{ServerState, SharedState};
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{RESOURCE_AGENT_KEY, Scope};

/// Whether the pane `wire_terminal_id` names is retained after its process
/// exited (ADR-0124).
fn pane_exited(s: &ServerState, wire_terminal_id: &WireResourceId) -> bool {
    s.idspace
        .resource_from_wire(wire_terminal_id)
        .is_some_and(|pane| s.retained().exit(pane).is_some())
}

/// Spawn the per-pane detector metadata drain (ADR-0046): the actor emits
/// edge-filtered [`AgentDetectEvent`](phux_terminal_api::agent_detect::AgentDetectEvent)s
/// and this task, which can reach `ServerState`, performs the authority check
/// and the metadata write.
pub(crate) fn spawn_agent_state_drain(
    state: SharedState,
    wire_terminal_id: WireResourceId,
    mut rx: tokio::sync::mpsc::Receiver<phux_terminal_api::agent_detect::AgentDetectEvent>,
) {
    use phux_terminal_api::agent_detect::AgentDetectEvent;

    tokio::task::spawn_local(async move {
        // The occupant record carries the program-set icon, so the drain
        // keeps both and rewrites the record when either changes.
        let mut occupant = None;
        let mut icon = None;
        while let Some(event) = rx.recv().await {
            let _publish_span = tracing::debug_span!("agent_publish", ?wire_terminal_id,).entered();
            let metrics = state
                .terminal_engine()
                .and_then(|engine| engine.host_metrics());
            let _timer = metrics.map(|metrics| metrics.agent_publish.timer());
            // Both the ask broadcast and the hook re-take the state lock, so
            // they are resolved under it and fired after it is released.
            let mut asked = None;
            let hook = state.with_mut(|s| {
                // ADR-0124: an exited pane's record was withdrawn; a report
                // queued before the detector stopped must not reassert it.
                if pane_exited(s, &wire_terminal_id) {
                    return None;
                }
                let scope = Scope::Resource(wire_terminal_id.clone());
                // Skip reading the prior record when no hook can run.
                let hooks_live = s.hook_dispatcher().is_some();
                match event {
                    AgentDetectEvent::Occupant(next) => {
                        occupant = Some(next);
                        publish_occupant(s, &wire_terminal_id, occupant.as_ref(), icon.as_ref());
                        None
                    }
                    AgentDetectEvent::Icon(next) => {
                        icon = next;
                        publish_occupant(s, &wire_terminal_id, occupant.as_ref(), icon.as_ref());
                        None
                    }
                    AgentDetectEvent::Ports(Some(ports)) => {
                        publish_ports(s, &scope, &ports);
                        None
                    }
                    // No answer any more: withdraw the list, never keep
                    // one that may be stale.
                    AgentDetectEvent::Ports(None) => {
                        s.metadata_delete(&scope, phux_protocol::wire::frame::RESOURCE_PORTS_KEY);
                        None
                    }
                    AgentDetectEvent::Retract => {
                        drain_retract(s, &wire_terminal_id, &scope, hooks_live)
                    }
                    AgentDetectEvent::Reidentified { kind, name } => {
                        drain_reidentified(s, &wire_terminal_id, &scope, hooks_live, &kind, &name)
                    }
                    AgentDetectEvent::State(report) => {
                        drain_state(s, &wire_terminal_id, &scope, hooks_live, &report)
                    }
                    AgentDetectEvent::AskSentinel(ask) => {
                        asked = drain_ask_sentinel(s, &wire_terminal_id, ask);
                        None
                    }
                }
            });
            if let Some(payload) = asked {
                broadcast_event(&state, Some(&wire_terminal_id), &payload.into_event());
            }
            if let Some(event) = hook {
                crate::hooks::fire_hook(&state, event);
            }
        }
    });
}

/// Write the pane's `phux.pane-occupant/v1` record with the program-set
/// icon in it. Before the detector's first reading there is no record to
/// write; the icon joins it then. A shell or interpreter hosting an agent
/// that declared a name (`phux agent set --name`, `PHUX_AGENT_NAME`) is
/// named after it, so lists read `fox · repo`, not `sh · repo`; a later
/// host in another process group is not.
fn publish_occupant(
    s: &mut ServerState,
    wire_terminal_id: &WireResourceId,
    occupant: Option<&phux_terminal_api::agent_detect::PaneOccupant>,
    icon: Option<&String>,
) {
    let Some(occupant) = occupant else { return };
    let scope = Scope::Resource(wire_terminal_id.clone());
    let mut record = occupant.clone();
    record.icon = icon.cloned();
    if let Some(name) = record
        .host
        .then(|| declared_name(s, wire_terminal_id, &scope))
        .flatten()
        && s.agent_records_mut()
            .hosts_declaration(wire_terminal_id, record.group)
    {
        record.foreground = name;
    }
    if let Ok(bytes) = serde_json::to_vec(&record) {
        s.metadata_set(
            &scope,
            phux_protocol::wire::frame::RESOURCE_PANE_OCCUPANT_KEY,
            bytes,
        );
    }
}

/// The agent name a writer declared in the pane's `phux.agent/v1` record,
/// never the detector's manifest name, and only one a client accepts as a
/// foreground.
fn declared_name(
    s: &ServerState,
    wire_terminal_id: &WireResourceId,
    scope: &Scope,
) -> Option<String> {
    if !s.agent_records().has_explicit_identity(wire_terminal_id) {
        return None;
    }
    let bytes = s.metadata().get(scope, RESOURCE_AGENT_KEY)?;
    let name = phux_agent_session::agent_record::AgentRecordJson::decode(&bytes)?.name;
    let name = name.trim();
    (!name.is_empty() && !name.contains('/') && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

/// Write the pane's `phux.ports/v1` record. The detector sends only a
/// changed list, and the store drops an identical write.
pub(crate) fn publish_ports(
    s: &mut ServerState,
    scope: &Scope,
    ports: &phux_core::process::PortsRecord,
) {
    if let Ok(bytes) = serde_json::to_vec(ports) {
        s.metadata_set(scope, phux_protocol::wire::frame::RESOURCE_PORTS_KEY, bytes);
    }
}

/// The drain's `AskSentinel` arm: the pane's `phux-ask` title changed
/// (ADR-0036 tier 2). Runs the edge through the same arbiter `REPORT_ASKED`
/// uses and returns the payload to broadcast, if any. A cleared marker
/// retracts only a sentinel-owned ask and broadcasts nothing.
fn drain_ask_sentinel(
    s: &mut ServerState,
    wire_terminal_id: &WireResourceId,
    ask: Option<phux_agent_session::asked::AskedPayload>,
) -> Option<phux_agent_session::asked::AskedPayload> {
    use phux_agent_session::asked::AskedSource;

    let terminal = s.idspace.resource_from_wire(wire_terminal_id)?;
    let emitted = if let Some(payload) = ask {
        s.report_agent_asked(terminal, AskedSource::Sentinel, payload)
            .emit_payload()
    } else {
        s.retract_agent_asked(terminal, AskedSource::Sentinel);
        None
    };
    // ADR-0136: the metadata flag is how a consumer sees a clear.
    crate::hub::metadata_mirror::publish_asked_flag(
        s,
        wire_terminal_id,
        s.agent_is_asked(terminal),
    );
    emitted
}

/// A retained pane's process exited, so its agent is gone: withdraw its
/// `phux.agent/v1` state to `unknown` in the retaining lock, as the
/// drain's `Retract` arm does, and return the hook that owes.
pub(crate) fn retract_on_retained_exit(
    s: &mut ServerState,
    pane: phux_core::ids::ResourceId,
    wire_terminal_id: &WireResourceId,
) -> Option<HookEvent> {
    s.registry().terminal(pane)?;
    let scope = Scope::Resource(wire_terminal_id.clone());
    // Its tree is gone, and with it every port it listened on.
    if s.metadata()
        .contains(&scope, phux_protocol::wire::frame::RESOURCE_PORTS_KEY)
    {
        publish_ports(s, &scope, &phux_core::process::PortsRecord::default());
    }
    let hooks_live = s.hook_dispatcher().is_some();
    drain_retract(s, wire_terminal_id, &scope, hooks_live)
}

/// The drain's `Retract` arm: the pane's agent is confirmed gone. A declared
/// record, or a detector record carrying a human's identity, is
/// withdrawn to `unknown` with its other fields kept; a record the detector
/// wrote alone is deleted; anything else is not ours.
fn drain_retract(
    s: &mut ServerState,
    wire_terminal_id: &WireResourceId,
    scope: &Scope,
    hooks_live: bool,
) -> Option<HookEvent> {
    if s.metadata().contains(
        scope,
        phux_protocol::wire::frame::RESOURCE_PROGRAM_STATUS_KEY,
    ) {
        return None;
    }
    let existing = s.metadata().get(scope, RESOURCE_AGENT_KEY);
    let prior = prior_state(hooks_live, existing.as_deref());
    if s.agent_records().is_declared(wire_terminal_id) {
        withdraw_declared(s, wire_terminal_id, scope, existing.as_deref())?;
        return retract_hook(wire_terminal_id, prior);
    }
    if !s.agent_records().detector_owns(wire_terminal_id) {
        return None;
    }
    let withdrawn = if s.agent_records().has_explicit_identity(wire_terminal_id) {
        phux_agent_session::state::withdraw_state(existing.as_deref())
    } else {
        None
    };
    match withdrawn {
        Some(bytes) => {
            s.metadata_set(scope, RESOURCE_AGENT_KEY, bytes);
        }
        None => {
            s.metadata_delete(scope, RESOURCE_AGENT_KEY);
        }
    }
    s.agent_records_mut()
        .note_detector_retract(wire_terminal_id);
    retract_hook(wire_terminal_id, prior)
}

/// Withdraw a declared record's state to `unknown`, keeping its writer's
/// other fields. `None` when there is nothing to withdraw.
fn withdraw_declared(
    s: &mut ServerState,
    wire_terminal_id: &WireResourceId,
    scope: &Scope,
    existing: Option<&[u8]>,
) -> Option<()> {
    let bytes = phux_agent_session::state::withdraw_state(existing)?;
    s.metadata_set(scope, RESOURCE_AGENT_KEY, bytes);
    s.agent_records_mut()
        .note_declaration_withdrawn(wire_terminal_id);
    Some(())
}

/// The drain's `Reidentified` arm: a different occupant now owns the pane.
/// One write landing on `unknown` (invariant I2 in `phux_agent_session::state`); a
/// declared record is withdrawn rather than corrected, and a pane with no
/// record is left without one.
fn drain_reidentified(
    s: &mut ServerState,
    wire_terminal_id: &WireResourceId,
    scope: &Scope,
    hooks_live: bool,
    kind: &str,
    name: &str,
) -> Option<HookEvent> {
    use crate::hooks::AGENT_STATE_UNKNOWN;
    if s.metadata().contains(
        scope,
        phux_protocol::wire::frame::RESOURCE_PROGRAM_STATUS_KEY,
    ) {
        return None;
    }

    let existing = s.metadata().get(scope, RESOURCE_AGENT_KEY)?;
    let prior = prior_state(hooks_live, Some(&existing));
    if s.agent_records().is_declared(wire_terminal_id) {
        withdraw_declared(s, wire_terminal_id, scope, Some(&existing))?;
        return retract_hook(wire_terminal_id, prior);
    }
    let owned = s.agent_records().identity_ownership(wire_terminal_id);
    let bytes =
        phux_agent_session::state::compose(Some(&existing), kind, name, AGENT_STATE_UNKNOWN, owned);
    s.metadata_set(scope, RESOURCE_AGENT_KEY, bytes);
    s.agent_records_mut().note_detector_write(wire_terminal_id);
    state_change_hook(wire_terminal_id, kind, name, prior, AGENT_STATE_UNKNOWN)
}

/// The drain's `State` arm: the detector derived a state for this pane.
///
/// A declared record outranks the detector (ADR-0046 §E). `kind`, `name` and
/// `state` are composed from one read under one lock (invariant I1). Where an
/// explicit writer's `kind` contradicts the detector, the `kind` is kept and
/// the state is withdrawn to `unknown` (invariant I2).
fn drain_state(
    s: &mut ServerState,
    wire_terminal_id: &WireResourceId,
    scope: &Scope,
    hooks_live: bool,
    report: &phux_terminal_api::agent_detect::AgentReport,
) -> Option<HookEvent> {
    let program_status = s.metadata().contains(
        scope,
        phux_protocol::wire::frame::RESOURCE_PROGRAM_STATUS_KEY,
    );
    if program_status && !s.resource_has_live_session(wire_terminal_id) {
        return None;
    }
    if s.agent_records().is_declared(wire_terminal_id) {
        return None;
    }
    let mut existing = s.metadata().get(scope, RESOURCE_AGENT_KEY);
    let prior = prior_state(hooks_live, existing.as_deref());
    let owned = s.agent_records().identity_ownership(wire_terminal_id);
    // The OSC error badge is derived attention, not a human declaration.
    if program_status
        && !s.agent_records().has_explicit_identity(wire_terminal_id)
        && let Some(mut record) = existing
            .as_deref()
            .and_then(phux_agent_session::agent_record::AgentRecordJson::decode)
    {
        record.attention = None;
        existing = Some(record.encode());
    }
    let contradicted = owned.kind
        && phux_agent_session::state::explicit_kind_is_contradicted(
            existing.as_deref(),
            &report.kind,
            &phux_agent_rules::rules::global(),
        );
    let (to, bytes) = if contradicted {
        let bytes = phux_agent_session::state::withdraw_state(existing.as_deref())?;
        (crate::hooks::AGENT_STATE_UNKNOWN, bytes)
    } else {
        let to = report.state.as_str();
        let bytes = phux_agent_session::state::compose(
            existing.as_deref(),
            &report.kind,
            &report.name,
            to,
            owned,
        );
        (to, bytes)
    };
    s.metadata_set(scope, RESOURCE_AGENT_KEY, bytes);
    if !contradicted {
        // Withdrawing is not authoring: the detector must not gain the right
        // to delete an explicit writer's record.
        s.agent_records_mut().note_detector_write(wire_terminal_id);
    }
    state_change_hook(wire_terminal_id, &report.kind, &report.name, prior, to)
}

/// The stored state before a detector write, if any.
struct Prior(Option<String>);

/// The prior state, read only when a hook could fire: `None` means no hook
/// is owed at all.
fn prior_state(hooks_live: bool, existing: Option<&[u8]>) -> Option<Prior> {
    hooks_live.then(|| Prior(phux_agent_session::state::stored_state(existing)))
}

/// The `agent-state-changed` event for a detector write, unless hooks are
/// off or the store already held that state.
fn state_change_hook(
    wire_terminal_id: &WireResourceId,
    kind: &str,
    name: &str,
    prior: Option<Prior>,
    to: &str,
) -> Option<HookEvent> {
    let Prior(from) = prior?;
    (from.as_deref() != Some(to))
        .then(|| HookEvent::agent_state_changed(wire_terminal_id, kind, name, from.as_deref(), to))
}

/// The `agent-state-changed` event for a withdrawn record: a write to
/// `unknown` with no identity.
fn retract_hook(wire_terminal_id: &WireResourceId, prior: Option<Prior>) -> Option<HookEvent> {
    state_change_hook(
        wire_terminal_id,
        "",
        "",
        prior,
        crate::hooks::AGENT_STATE_UNKNOWN,
    )
}

#[cfg(test)]
mod agent_drain_tests;
