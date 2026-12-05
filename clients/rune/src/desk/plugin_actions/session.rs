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
            != Some(scope.invoking)
    {
        return false;
    }
    let mut observed = super::capture_target(control, Some(&scope.resource), Some(scope.group));
    observed.route.clone_from(&scope.target.route);
    observed.transport.clone_from(&scope.target.transport);
    observed == scope.target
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

fn poll_workers(d: &mut Dialogue) -> Result<bool, String> {
    let mut changed = if let Some(result) = receive(&mut d.starting) {
        d.session = Some(result?);
        true
    } else {
        false
    };
    if let Some(result) = receive(&mut d.preparing) {
        result?;
        changed = true;
    }
    Ok(changed)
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
        let Some(scope) = self.plugin_scope(&request) else {
            return self.say(NoticeKind::Error, "Plugin action refused: exact live client, session, resource, activation and placement evidence is required.");
        };
        let path = self.plugins.actions.config.clone();
        let expected = self.plugins.actions.snapshot.clone();
        let starting = worker(self.waker.clone(), move || {
            let loaded = phux_plugin::catalog::CatalogSnapshot::load(&path, scope.generation)
                .map_err(|e| e.to_string())?;
            if Some(&loaded) != expected.as_ref() {
                return Err(
                    "Plugin configuration changed before launch; invoke again after reload.".into(),
                );
            }
            phux_plugin::session::start_action_session_blocking(&path, &request, SUPPORTED)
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
                    owned: Vec::new(),
                    next_handle: 0,
                    native: None,
                    closing: None,
                    preparing: None,
                    started: std::time::Instant::now(),
                    failures: std::collections::VecDeque::new(),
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
        let resource = self.keyboard()?.0.clone();
        let group = self.connection.tabs.list.iter().find(|tab| tab.active)?.id;
        let scope = Scope {
            client: Arc::downgrade(client),
            namespace: self.connection.namespace(),
            epoch: self.connection.epoch,
            generation: self.plugins.actions.snapshot.as_ref()?.generation,
            route: self.machines.current.clone(),
            target,
            resource,
            group,
            plugin: request.plugin_id.clone(),
            invoking: request.context.client?,
            context: request.context.clone(),
        };
        self.plugin_scope_current(&scope).then_some(scope)
    }

    pub(super) fn plugin_scope_current(&self, scope: &Scope) -> bool {
        if self.connection.namespace() != scope.namespace || self.machines.current != scope.route {
            return false;
        }
        if self.plugins.actions.snapshot.as_ref().map(|s| s.generation) != Some(scope.generation) {
            return false;
        }
        let Some(client) = &self.connection.client else {
            return false;
        };
        if !scope.owns(client) {
            return false;
        }
        client.with_control(|control| matches_control(scope, control))
    }

    pub(in crate::desk) fn plugin_popup_permitted(&self, serial: u64) -> bool {
        self.plugins
            .dialogue
            .as_ref()
            .is_some_and(|d| d.serial == serial && self.plugin_scope_current(&d.scope))
    }

    pub(in crate::desk) fn plugin_popup_admitted(
        &self,
        serial: u64,
        control: &phux_client_runtime::control::ControlPlane,
    ) -> bool {
        self.plugins
            .dialogue
            .as_ref()
            .is_some_and(|d| d.serial == serial && matches_control(&d.scope, control))
    }

    pub(super) fn pump_plugin_dialogue(&mut self) -> bool {
        let Some(mut dialogue) = self.plugins.dialogue.take() else {
            return false;
        };
        if !self.plugin_scope_current(&dialogue.scope)
            || !self.plugin_presentations_current(&dialogue)
        {
            self.close_plugin_presentations(&mut dialogue);
            self.say(
                NoticeKind::Info,
                "Plugin invocation retired: captured client, catalog or target changed.",
            );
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

    fn advance_plugin_dialogue(&mut self, dialogue: &mut Dialogue) -> Option<bool> {
        if self.plugin_finished(dialogue) || !self.poll_plugin_presentation(dialogue) {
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
            .is_some_and(|d| self.plugin_scope_current(&d.scope));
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
