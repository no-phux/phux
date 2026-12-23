//! Once-only native `RESOURCE_CREATE` keeps the immutable host birth receipt.
//! `send_command` is the existing runtime extension point, not a replay journal.
use super::{Birth, Creation, Dialogue, ExecutionOwnership, RetiredPending, Scope};
use crate::desk::Desk;
use phux_client_runtime::{
    Client,
    control::{SpawnRequest, TerminalCreationOutcome},
};
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, Committed, ExitPolicy, LaunchMode, LaunchSpec,
};

impl Desk {
    pub(super) fn queue_plugin_creation(
        d: &mut Dialogue,
        client: &Client,
        request: SpawnRequest,
        operation: phux_protocol::ids::OperationId,
    ) -> Option<u32> {
        if !std::ptr::eq(d.scope.owner.as_ref(), client) || !courier_ready(d, operation) {
            return None;
        }
        let command = Command::ResourceCreate {
            operation,
            session: d.scope.session,
            kind: phux_protocol::ResourceKind::Terminal,
            launch: Some(Box::new(
                LaunchSpec::new(request.command.unwrap_or_default())
                    .with_cwd(request.cwd)
                    .with_env(request.env.unwrap_or_default()),
            )),
            name: None,
            on_exit: ExitPolicy::Remove,
            launch_mode: LaunchMode::Immediate,
            placement: None,
            retain_secs: None,
        };
        let request = client.with_control(|control| {
            super::session::matches_dialogue_control(d, control)
                .then(|| control.send_command(command))
        })?;
        if let Some(courier) = d.courier.as_mut() {
            courier.prepared = None;
        }
        d.creations.push(Creation {
            request,
            operation,
            birth: None,
            ownership: if d.session.is_some() {
                ExecutionOwnership::Invocation
            } else {
                ExecutionOwnership::Persistent
            },
            observed: false,
            placement: None,
            termination: None,
            uncertain: false,
        });
        Some(request)
    }

    pub(in crate::desk) fn begin_plugin_popup_creation(
        &mut self,
        client: &Client,
        serial: u64,
        request: SpawnRequest,
    ) -> Result<Option<u32>, String> {
        let mut d = self
            .plugins
            .dialogue
            .take()
            .ok_or("Invocation retired before courier admission.")?;
        let queued = if d.serial != serial {
            Err("Original popup owner changed.".into())
        } else if d.courier_start.is_some() {
            Ok(None)
        } else {
            self.begin_plugin_creation(&mut d, client, request)
        };
        self.plugins.dialogue = Some(d);
        queued
    }

    pub(in crate::desk) fn plugin_command_result(
        &mut self,
        client: &Client,
        request: u32,
        result: &CommandResult,
    ) -> bool {
        if self.plugin_termination_result(client, request, result) {
            return true;
        }
        if self.retired_birth_result(client, request, result) {
            return true;
        }
        if !self.connection.owns_client(client) {
            return false;
        }
        let Some(mut d) = self.plugins.dialogue.take() else {
            return false;
        };
        let Some(at) = d
            .creations
            .iter()
            .position(|create| create.request == request)
        else {
            self.plugins.dialogue = Some(d);
            return false;
        };
        let current = self.plugin_dialogue_current(&d);
        let outcome = settle(&d.scope, &mut d.creations[at], result, current);
        if matches!(outcome, TerminalCreationOutcome::Refused { .. }) {
            d.creations.remove(at);
        }
        if !current {
            if matches!(outcome, TerminalCreationOutcome::Unknown { .. }) {
                d.unresolved
                    .push(super::UnresolvedCreation { request, outcome });
            }
            d.waiting = None;
            if self.connection.popup.owned_by(d.serial) {
                self.close_popup(client, false);
            }
            self.begin_plugin_retirement(&mut d);
            return true;
        }
        if let TerminalCreationOutcome::LiveTarget { terminal_id } = &outcome {
            // Unlike SPAWN_RESOURCE, an unplaced RESOURCE_CREATE does not subscribe.
            client.with_control(|control| {
                if super::session::matches_dialogue_control(&d, control) {
                    control.attach_terminal(terminal_id);
                    control.refresh_topology();
                }
            });
        }
        self.plugins.dialogue = Some(d);
        self.plugin_creation(client, request, &outcome)
    }

    fn retired_birth_result(
        &mut self,
        client: &Client,
        request: u32,
        result: &CommandResult,
    ) -> bool {
        let Some(r) = self.plugins.retiring.iter_mut().find(|r| {
            r.scope
                .client
                .upgrade()
                .is_some_and(|owner| std::ptr::eq(owner.as_ref(), client))
                && r.creations.iter().any(|create| create.request == request)
        }) else {
            return false;
        };
        settle_retired(r, request, result)
    }
}

fn courier_ready(d: &Dialogue, operation: phux_protocol::ids::OperationId) -> bool {
    let Some(session) = &d.session else {
        return true;
    };
    d.courier.as_ref().is_some_and(|courier| {
        courier.prepared == Some(operation)
            && courier
                .lease
                .as_ref()
                .is_some_and(|lease| lease.path() == session.invocation_path())
    })
}

pub(super) fn settle_retired(
    r: &mut super::Retirement,
    request: u32,
    result: &CommandResult,
) -> bool {
    let Some(at) = r
        .creations
        .iter()
        .position(|create| create.request == request)
    else {
        return false;
    };
    let current = r
        .scope
        .owner
        .with_control(|control| super::ownership::cleanup_control_current(&r.scope, control));
    let outcome = settle(&r.scope, &mut r.creations[at], result, current);
    if matches!(outcome, TerminalCreationOutcome::Refused { .. }) {
        r.creations.remove(at);
    }
    if matches!(outcome, TerminalCreationOutcome::Unknown { .. }) {
        r.unresolved
            .push(super::UnresolvedCreation { request, outcome });
    }
    if matches!(r.pending, Some(RetiredPending::Spawn(id)) if id == request) {
        r.pending = None;
    }
    true
}

fn settle(
    scope: &Scope,
    create: &mut Creation,
    result: &CommandResult,
    current: bool,
) -> TerminalCreationOutcome {
    match result {
        CommandResult::OkWith(CommandValue::Committed(receipt)) => {
            match witness(scope, create, receipt) {
                Ok(birth) => {
                    let terminal_id = birth.target.resource.clone();
                    create.birth = Some(birth);
                    TerminalCreationOutcome::LiveTarget { terminal_id }
                }
                Err(message) => {
                    create.uncertain = true;
                    TerminalCreationOutcome::Unknown { message }
                }
            }
        }
        CommandResult::Refused(reason) => TerminalCreationOutcome::Refused {
            message: format!("Native creation refused: {reason:?}"),
        },
        // Pending::Extension synthesizes InvalidCommand on loss. Only an actual
        // current-scope server error can be a definite refusal.
        CommandResult::Error { code, message }
            if current && !matches!(code, phux_protocol::wire::frame::ErrorCode::Unknown(_)) =>
        {
            TerminalCreationOutcome::Refused {
                message: message.clone(),
            }
        }
        _ => {
            create.uncertain = true;
            TerminalCreationOutcome::Unknown { message: "Native creation outcome is unknown; no replay or substitute resource lookup is allowed.".into() }
        }
    }
}

fn receipt_scope(scope: &Scope, receipt: &Committed) -> bool {
    receipt
        .authority
        .is_none_or(|authority| Some(authority.to_string()) == scope.target.authority)
        && receipt
            .session
            .is_none_or(|session| session == scope.session)
}

fn witness(scope: &Scope, create: &Creation, receipt: &Committed) -> Result<Birth, String> {
    if receipt.operation != create.operation || receipt.replayed || !receipt_scope(scope, receipt) {
        return Err("Creation receipt does not prove this once-only operation's birth.".into());
    }
    let resource = receipt
        .resource
        .ok_or("Creation receipt has no durable resource key.")?;
    let target = receipt
        .target
        .clone()
        .ok_or("Creation receipt has no immutable live target.")?;
    if Some(super::hex_id(target.instance.as_bytes())) != scope.target.instance
        || target.resource == scope.resource
        || Some(resource.to_string()) == scope.target.resource
    {
        return Err("Creation receipt's execution identity does not match the admitted server/new resource.".into());
    }
    Ok(Birth { resource, target })
}
