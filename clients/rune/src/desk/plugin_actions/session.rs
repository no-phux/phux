//! Nonblocking session bridge and exact, private invocation admission.
use super::{Dialogue, Scope, receive, worker};
use crate::desk::{Desk, NoticeKind};
use phux_client_runtime::control::Status;
use phux_plugin::PluginActionRequest;
use phux_plugin::wire::{Capability, EffectResult};
use std::sync::Arc;

pub(super) const SUPPORTED: &[Capability] = &[
    Capability::ClientPick,
    Capability::ClientInput,
    Capability::PanesRead,
    Capability::PathsRead,
    Capability::PanesFocus,
    Capability::PanesResize,
    Capability::PanesOpen,
    Capability::PanesClose,
    Capability::PanesPaste,
    Capability::ClientNotify,
];

pub(super) fn matches_control(
    scope: &Scope,
    control: &phux_client_runtime::control::ControlPlane,
) -> bool {
    if control.status() != Status::Attached
        || control.connection_epoch() != scope.epoch
        || control
            .attached_client_id()
            .map(phux_protocol::ClientId::get)
            != scope.invoking
    {
        return false;
    }
    if control
        .organization()
        .resource_by_live(&scope.resource)
        .is_none_or(|record| record.session != scope.session)
    {
        return false;
    }
    let mut observed = super::capture_target(control, Some(&scope.resource), Some(scope.group));
    observed.route.clone_from(&scope.target.route);
    observed.transport.clone_from(&scope.target.transport);
    observed == scope.target
}

pub(super) fn matches_dialogue_control(
    d: &Dialogue,
    control: &phux_client_runtime::control::ControlPlane,
) -> bool {
    d.session.as_ref().is_none_or(|s| !s.is_retired()) && matches_control(&d.scope, control)
}

const fn execution_placement_observed(target: &phux_plugin::ActionTarget) -> bool {
    matches!(
        (
            &target.authority,
            &target.session,
            &target.resource,
            target.activation,
            &target.instance,
            &target.arrangement,
            &target.entry
        ),
        (
            Some(_),
            Some(_),
            Some(_),
            Some(_),
            Some(_),
            Some(_),
            Some(_)
        )
    )
}

pub(super) fn missing_capture(request: &PluginActionRequest) -> String {
    let target = &request.context.target;
    let fields = [
        ("authority", target.authority.is_some()),
        ("session", target.session.is_some()),
        ("resource", target.resource.is_some()),
        ("activation", target.activation.is_some()),
        ("instance", target.instance.is_some()),
        ("arrangement", target.arrangement.is_some()),
        ("entry", target.entry.is_some()),
    ];
    let missing: Vec<_> = fields
        .into_iter()
        .filter_map(|(name, observed)| (!observed).then_some(name))
        .collect();
    if missing.is_empty() {
        "none; private current view/session fence did not match".into()
    } else {
        missing.join(", ")
    }
}

fn poll_workers(d: &mut Dialogue) -> Result<bool, String> {
    let started = match receive(&mut d.starting) {
        Some(result) => {
            d.session = Some(result?);
            true
        }
        None => false,
    };
    let prepared = match receive(&mut d.preparing) {
        Some(result) => {
            result?;
            true
        }
        None => false,
    };
    Ok(started | prepared)
}

fn captured_arrangement(
    client: &phux_client_runtime::Client,
) -> Option<(
    phux_protocol::ids::SessionKey,
    phux_protocol::ids::ArrangementKey,
)> {
    client.with_control(|control| {
        let selected = phux_protocol::ids::SessionId::new(control.selected_session()?);
        let organization = control.organization();
        if !organization.is_live() {
            return None;
        }
        let row = organization.session_by_live(selected)?;
        Some((row.key, row.arrangement?))
    })
}

fn captured_screen_source(
    client: &phux_client_runtime::Client,
    resource: &phux_protocol::ids::ResourceId,
    view: Option<phux_client_runtime::ViewId>,
) -> Result<Option<(u64, u64)>, &'static str> {
    let terminal = client.with_control(|c| {
        c.organization()
            .resource_by_live(resource)
            .is_some_and(|r| r.kind == phux_protocol::ids::ResourceKind::Terminal)
    });
    if !terminal {
        return Ok(None);
    }
    let committed = client
        .publication()
        .acquire(resource)
        .ok_or("No committed terminal publication.")?;
    let visible = view
        .and_then(|view| client.acquire_view(view))
        .ok_or("No current visible terminal source.")?;
    let source = (committed.stream_id, committed.bootstrap_id);
    if source != (visible.stream_id, visible.bootstrap_id) {
        return Err("Visible and committed sources differ.");
    }
    Ok(Some(source))
}

/// A resize reboots the same terminal stream without changing its execution.
/// Never borrow another stream or an older bootstrap of the captured stream.
pub(super) const fn screen_source_current(expected: (u64, u64), observed: (u64, u64)) -> bool {
    expected.0 == observed.0 && observed.1 >= expected.1
}

fn pending_expired(d: &Dialogue) -> bool {
    let pending = d.waiting.is_some() || d.starting.is_some() || d.preparing.is_some();
    pending && d.started.elapsed() >= phux_plugin::session::MAX_SESSION_DURATION
}

impl Desk {
    pub(in crate::desk) fn invoke_plugin_key(&mut self, plugin: &str, id: &str) {
        let action = self
            .plugins
            .actions
            .catalog
            .iter()
            .find(|a| a.plugin == plugin && a.id == id)
            .cloned();
        match action {
            Some(action) => {
                self.run_plugin_action_as(action, phux_plugin::ActionSource::RunePalette);
            }
            None => self.say(NoticeKind::Error, "The bound plugin action is unavailable."),
        }
    }

    pub(super) fn start_plugin_dialogue(&mut self, request: PluginActionRequest) {
        if !self.plugin_retirement_capacity() {
            return;
        }
        let Some(scope) = self.plugin_scope(&request) else {
            return self.say(NoticeKind::Error, format!("Plugin action refused: exact private runtime/window, session, resource, activation and placement evidence is required. Missing captured fields: {}.", missing_capture(&request)));
        };
        let Some(catalog) = self.plugins.actions.snapshot.clone() else {
            return;
        };
        let starting = worker(self.waker.clone(), move || {
            phux_plugin::session::start_catalog_action_session_blocking(
                &catalog, &request, SUPPORTED,
            )
            .map_err(|e| e.to_string())
        });
        match starting {
            Ok(starting) => {
                self.plugins.invocation += 1;
                self.plugins.dialogue = Some(Dialogue {
                    serial: self.plugins.invocation,
                    scope,
                    starting: Some(starting),
                    session: None,
                    prompt: None,
                    waiting: None,
                    unresolved: Vec::new(),
                    creations: Vec::new(),
                    courier: None,
                    courier_start: None,
                    owned: Vec::new(),
                    next_handle: 0,
                    native: None,
                    closing: None,
                    preparing: None,
                    started: std::time::Instant::now(),
                    failures: std::collections::VecDeque::new(),
                    completed: false,
                });
            }
            Err(why) => self.say(NoticeKind::Error, why),
        }
    }

    pub(super) fn plugin_scope(&self, request: &PluginActionRequest) -> Option<Scope> {
        let client = self.connection.client.as_ref()?;
        let target = request.context.target.clone();
        if !execution_placement_observed(&target) {
            return None;
        }
        let (resource, view) = self.keyboard()?;
        let resource = resource.clone();
        let screen_source = captured_screen_source(client, &resource, view).ok()?;
        let group = self.connection.tabs.list.iter().find(|tab| tab.active)?.id;
        let (session, arrangement) = captured_arrangement(client)?;
        let scope = Scope {
            owner: client.clone(),
            client: Arc::downgrade(client),
            namespace: self.connection.namespace(),
            epoch: self.connection.epoch,
            generation: self.plugins.actions.snapshot.as_ref()?.generation,
            route: self.machines.current.clone(),
            target,
            session,
            arrangement,
            resource: resource.clone(),
            group,
            plugin: request.plugin_id.clone(),
            invoking: request.context.client,
            context: request.context.clone(),
            cwd: client.with_control(|control| {
                control
                    .topology()
                    .and_then(|topo| topo.pane(&resource))
                    .and_then(|pane| pane.cwd.clone())
            }),
            screen_source,
        };
        self.plugin_scope_current(&scope).then_some(scope)
    }

    pub(super) fn plugin_dialogue_current(&self, d: &Dialogue) -> bool {
        self.plugin_scope_current(&d.scope) && d.session.as_ref().is_none_or(|s| !s.is_retired())
    }

    pub(super) fn plugin_scope_current(&self, scope: &Scope) -> bool {
        self.plugins.actions.snapshot.as_ref().map(|s| s.generation) == Some(scope.generation)
            && self.plugin_connection_current(scope)
    }

    pub(super) fn plugin_connection_current(&self, scope: &Scope) -> bool {
        if self.connection.namespace() != scope.namespace || self.machines.current != scope.route {
            return false;
        }
        let Some(client) = &self.connection.client else {
            return false;
        };
        if !scope.owns(client) {
            return false;
        }
        if let Some(expected) = scope.screen_source {
            let observed = client
                .publication()
                .acquire(&scope.resource)
                .map(|frame| (frame.stream_id, frame.bootstrap_id));
            if !observed.is_some_and(|source| screen_source_current(expected, source)) {
                return false;
            }
        }
        client.with_control(|control| matches_control(scope, control))
    }

    pub(in crate::desk) fn plugin_popup_permitted(&self, serial: u64) -> bool {
        self.plugins
            .dialogue
            .as_ref()
            .is_some_and(|d| d.serial == serial && self.plugin_dialogue_current(d))
    }

    pub(super) fn pump_plugin_dialogue(&mut self) -> bool {
        let Some(mut dialogue) = self.plugins.dialogue.take() else {
            return false;
        };
        if self.plugin_finished(&mut dialogue) {
            return true;
        }
        if !self.plugin_dialogue_current(&dialogue) || !self.plugin_presentations_current(&dialogue)
        {
            let reason = self.plugin_scope_retirement_reason(&dialogue);
            self.close_plugin_presentations(&mut dialogue);
            self.say(NoticeKind::Info, reason);
            return true;
        }
        if pending_expired(&dialogue) {
            self.close_plugin_presentations(&mut dialogue);
            self.say(NoticeKind::Error, "Extension continuation deadline expired. Pending mutations may have unknown delivery; do not retry blindly.");
            return true;
        }
        let mut changed = match poll_workers(&mut dialogue) {
            Ok(changed) => changed,
            Err(why) => {
                self.close_plugin_presentations(&mut dialogue);
                self.say(NoticeKind::Error, why);
                return true;
            }
        };
        let Some(advanced) = self.advance_plugin_dialogue(&mut dialogue) else {
            self.close_plugin_presentations(&mut dialogue);
            return true;
        };
        changed |= advanced;
        self.plugins.dialogue = Some(dialogue);
        changed
    }

    fn plugin_scope_retirement_reason(&self, d: &Dialogue) -> String {
        let facts = d.scope.owner.with_control(|control| {
            (
                control.connection_epoch(),
                control
                    .attached_client_id()
                    .map(phux_protocol::ClientId::get),
                super::capture_target(control, Some(&d.scope.resource), Some(d.scope.group)),
            )
        });
        let screen = d
            .scope
            .owner
            .publication()
            .acquire(&d.scope.resource)
            .map(|frame| (frame.stream_id, frame.bootstrap_id));
        let private = (
            self.connection.namespace() == d.scope.namespace,
            self.connection
                .client
                .as_ref()
                .is_some_and(|c| d.scope.owns(c)),
            self.plugin_presentations_current(d),
        );
        format!(
            "Plugin invocation retired: private owner/catalog/presentation fence changed (namespace/client/presentation={private:?}; source={:?}/{screen:?}). Expected epoch={} client={:?} target={:?}; observed epoch={} client={:?} target={:?}; generation={:?}/{}.",
            d.scope.screen_source,
            d.scope.epoch,
            d.scope.invoking,
            d.scope.target,
            facts.0,
            facts.1,
            facts.2,
            self.plugins.actions.snapshot.as_ref().map(|s| s.generation),
            d.scope.generation
        )
    }

    fn advance_plugin_dialogue(&mut self, dialogue: &mut Dialogue) -> Option<bool> {
        if !self.poll_plugin_presentation(dialogue) {
            return None;
        }
        let mut changed = dialogue
            .native
            .as_ref()
            .is_some_and(|n| !n.panes.is_empty() || n.result.is_some());
        if !self.poll_native_plan(dialogue) {
            return None;
        }
        if dialogue.prompt.is_some() || dialogue.waiting.is_some() {
            return Some(changed);
        }
        let request = dialogue
            .session
            .as_mut()
            .and_then(|s| s.try_next_request().ok());
        if let Some(request) = request {
            if !self.apply_plugin_effect(dialogue, request) {
                return None;
            }
            changed = true;
        }
        Some(changed)
    }

    fn plugin_finished(&mut self, d: &mut Dialogue) -> bool {
        let Some(session) = d.session.as_mut() else {
            return false;
        };
        let output = match session.try_finish() {
            Ok(output) => output,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return false,
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                self.close_plugin_presentations(d);
                self.say(
                    NoticeKind::Error,
                    "Plugin worker stopped without completion.",
                );
                return true;
            }
        };
        d.completed = true;
        self.close_plugin_presentations(d);
        let kind = if output.outcome == phux_plugin::session::SessionOutcome::Completed {
            NoticeKind::Info
        } else {
            NoticeKind::Error
        };
        let message = format!(
            "Plugin {:?}: {} {}",
            output.outcome, output.message, output.diagnostics
        );
        self.plugins.actions.note(message.clone());
        self.say(kind, message);
        true
    }

    pub(in crate::desk) fn retire_plugin_dialogue(&mut self, reason: &str) {
        if let Some(mut dialogue) = self.plugins.dialogue.take() {
            if let Some(prompt) = dialogue.prompt.take() {
                dialogue.reply(
                    prompt.request,
                    EffectResult::Cancelled {
                        reason: reason.into(),
                    },
                );
            }
            self.close_plugin_presentations(&mut dialogue);
            // Drop cancels even while a child is waiting for a reply. A late
            // startup result is dropped with its receiver and cancels as well.
        }
    }

    pub(crate) fn answer_plugin_prompt(
        &mut self,
        serial: u64,
        request: u64,
        selected: Option<String>,
    ) {
        let owns = self.plugins.dialogue.as_ref().is_some_and(|d| {
            d.serial == serial && d.prompt.as_ref().is_some_and(|p| p.request == request)
        });
        if !owns {
            return;
        }
        let current = self
            .plugins
            .dialogue
            .as_ref()
            .is_some_and(|d| self.plugin_dialogue_current(d));
        if !current {
            self.retire_plugin_dialogue("Stale prompt.");
            return;
        }
        let Some(dialogue) = self.plugins.dialogue.as_mut() else {
            return;
        };
        let Some(prompt) = dialogue.prompt.take() else {
            return;
        };
        let result = match selected {
            Some(id) if prompt.hits().iter().any(|item| item.id == id) => EffectResult::Success {
                value: phux_plugin::wire::EffectValue::Pick { id },
            },
            Some(_) => EffectResult::Refused {
                reason: "Unknown picker item.".into(),
            },
            None => prompt.value().map_or_else(
                || EffectResult::Refused {
                    reason: "No matching item.".into(),
                },
                |value| EffectResult::Success { value },
            ),
        };
        if !dialogue.reply(prompt.request, result) {
            self.retire_plugin_dialogue("Reply channel unavailable.");
        }
    }

    pub(crate) fn cancel_plugin_prompt(&mut self) {
        let Some(dialogue) = self.plugins.dialogue.as_mut() else {
            return;
        };
        let Some(prompt) = dialogue.prompt.take() else {
            return;
        };
        if !dialogue.reply(
            prompt.request,
            EffectResult::Cancelled {
                reason: "Cancelled by user.".into(),
            },
        ) {
            self.retire_plugin_dialogue("Reply channel unavailable.");
        }
    }
}
