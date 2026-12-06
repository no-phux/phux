//! Native typed creation is the sole extension settlement route. Legacy events
//! remain available to ordinary consumers but never settle the dialogue twice.
use super::{Dialogue, Waiting};
use crate::desk::Desk;
use phux_client_runtime::{Client, control::TerminalCreationOutcome};
use phux_plugin::wire::EffectResult;

fn birth_proves_live_target(
    dialogue: Option<&Dialogue>,
    request: u32,
    resource: &phux_protocol::ids::ResourceId,
) -> bool {
    dialogue.is_some_and(|d| {
        d.creations.iter().any(|create| {
            create.request == request
                && create
                    .birth
                    .as_ref()
                    .is_some_and(|birth| birth.target.resource == *resource)
        })
    })
}

impl Desk {
    pub(in crate::desk) fn plugin_creation(
        &mut self,
        client: &Client,
        request: u32,
        outcome: &TerminalCreationOutcome,
    ) -> bool {
        if self.retire_plugin_spawn_answer(client, request, outcome) {
            return true;
        }
        if !self.connection.owns_client(client) {
            return false;
        }
        let open = self.plugins.dialogue.as_ref().is_some_and(
            |d| matches!(d.waiting, Some(Waiting::Open { spawn, .. }) if spawn == request),
        );
        let overlay = self.plugins.dialogue.as_ref().is_some_and(|d| {
            self.connection.popup.owned_by(d.serial) && self.connection.popup.owns_request(request)
        });
        if !open && !overlay {
            return false;
        }
        if let TerminalCreationOutcome::LiveTarget { terminal_id } = outcome {
            if !birth_proves_live_target(self.plugins.dialogue.as_ref(), request, terminal_id) {
                return self.plugin_creation_failure(client, request, &TerminalCreationOutcome::Unknown { message: "A numeric creation projection is not an immutable host birth receipt; no placement was admitted.".into() }, overlay);
            }
            if open {
                return self.plugin_spawned(client, request, Some(terminal_id), None);
            }
            return self.popup_spawned(client, request, Some(terminal_id), None);
        }
        self.plugin_creation_failure(client, request, outcome, overlay)
    }

    fn plugin_creation_failure(
        &mut self,
        client: &Client,
        correlation: u32,
        outcome: &TerminalCreationOutcome,
        overlay: bool,
    ) -> bool {
        let Some(mut d) = self.plugins.dialogue.take() else {
            return false;
        };
        let request = match d.waiting.take() {
            Some(Waiting::Open { request, .. } | Waiting::Overlay { request }) => request,
            waiting => {
                d.waiting = waiting;
                self.plugins.dialogue = Some(d);
                return false;
            }
        };
        if overlay {
            self.close_popup(client, false);
        }
        self.connection.spawn_servers.remove(&correlation);
        let result = match outcome {
            TerminalCreationOutcome::Unknown { message } => {
                d.unresolved.push(super::UnresolvedCreation {
                    request: correlation,
                    outcome: outcome.clone(),
                });
                EffectResult::UnknownDelivery {
                    reason: message.clone(),
                }
            }
            TerminalCreationOutcome::Refused { message } => {
                super::effects::refused(message.clone())
            }
            TerminalCreationOutcome::LiveTarget { .. } => unreachable!(),
        };
        self.finish_creation_reply(d, request, result);
        true
    }

    fn finish_creation_reply(&mut self, mut d: Dialogue, request: u64, result: EffectResult) {
        if d.reply(request, result) {
            self.plugins.dialogue = Some(d);
        } else {
            self.close_plugin_presentations(&mut d);
        }
    }
}
