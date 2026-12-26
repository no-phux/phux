//! Local command dispatch.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{
    AttachSize, Command, CommandResult, CommandValue, ErrorCode, RolePolicy,
};

use crate::runtime::commands::attach_terminal::{
    apply_attach_size, handle_attach_terminal, subscribe_deferred_attach,
};
use crate::runtime::commands::kill::{
    handle_close_tab_resources, handle_kill_resource_if, handle_kill_terminal,
    handle_kill_terminals, kill_attribution,
};
use crate::runtime::commands::lifecycle::{handle_detach_clients, handle_detach_terminal};
use crate::runtime::commands::resource_events::handle_subscribe_terminal_events;
use crate::runtime::commands::routing::CommandContext;
use crate::runtime::commands::state_query::{handle_get_perf, handle_get_state_federated};

/// Run a routed command on this server and return its result.
#[allow(
    clippy::too_many_lines,
    reason = "one flat dispatch arm per wire command keeps the catalog auditable"
)]
pub(super) async fn dispatch_local(
    ctx: &CommandContext,
    command: Command,
    claim: Option<&super::super::operation_dedupe::OperationClaim>,
) -> CommandResult {
    let CommandContext {
        state,
        client_id,
        out_tx,
        root_token,
        ..
    } = ctx;
    let client_id = *client_id;
    let input_lane = ctx.input_lane.as_ref();

    if let Some(kind) = super::kind_commands::kind(ctx, &command) {
        return super::kind_commands::dispatch(kind, ctx, command, claim).await;
    }

    match command {
        Command::AttachResource {
            terminal_id,
            role_policy,
            agent_after_seq,
            size,
        } => {
            dispatch_attach_resource(
                ctx,
                &terminal_id,
                role_policy.unwrap_or_default(),
                agent_after_seq,
                size,
            )
            .await
        }
        Command::DetachResource { terminal_id } => {
            handle_detach_terminal(state, client_id, &terminal_id).await
        }
        Command::GetState { scope } => {
            handle_get_state_federated(state, client_id, &scope, out_tx).await
        }
        Command::GetPerf { reset } => handle_get_perf(state, reset),
        Command::DescribeApi => super::super::api::describe(state),
        Command::PrivacyStatus => super::super::privacy::handle(state, client_id).await,
        Command::Credentials { op } => super::super::credentials::handle(ctx, op).await,
        Command::HostChecklist => super::super::checklist::handle(state).await,
        Command::AgentSessionEndpoint { agent_session_id } => {
            super::super::agent_endpoint::handle(state, client_id, &agent_session_id).await
        }
        Command::PerfControl { op } => super::super::perf_control::handle(state, op).await,
        Command::KillResources { ids, operation_id } => {
            handle_kill_terminals(state, client_id, &ids, operation_id).await
        }
        Command::CloseTabResources { ids } => handle_close_tab_resources(state, &ids),
        Command::HoldClose {
            ids,
            grace_ms,
            end_session,
        } => crate::runtime::undo_close::handle_hold(
            state,
            client_id,
            &ids,
            grace_ms,
            end_session,
            root_token,
        ),
        Command::ReopenClosed { ids } => crate::runtime::undo_close::handle_reopen(state, &ids),
        Command::DetachClients { session } => handle_detach_clients(state, session.as_deref()),
        Command::KillResource {
            terminal_id,
            operation_id,
        } => handle_kill_terminal(
            state,
            &terminal_id,
            kill_attribution(client_id, operation_id),
        ),
        Command::KillResourceIf {
            terminal_id,
            precondition,
            operation_id,
        } => handle_kill_resource_if(
            state,
            &terminal_id,
            &precondition,
            kill_attribution(client_id, operation_id),
        ),
        Command::OpenListener {
            transport,
            port_range,
            linger_secs,
        } => super::super::ephemeral_listener::handle_open_listener(
            state,
            client_id,
            super::super::ephemeral_listener::OpenRequest {
                transport,
                port_range,
                linger_secs,
            },
            input_lane,
            root_token,
        ),
        Command::DelegateAgent {
            operation,
            session,
            ttl_secs,
        } => super::super::delegation::handle_delegate_agent(
            state, client_id, operation, &session, ttl_secs, input_lane, root_token,
        ),
        Command::RevokeDelegation { credential_id, .. } => {
            super::super::delegation::handle_revoke_delegation(state, &credential_id)
        }
        Command::SubscribeResourceEvents {
            terminal_id,
            event_types,
        } => handle_subscribe_terminal_events(state, client_id, &terminal_id, event_types, out_tx),
        Command::Share { name, request } => {
            let (local_owner, actor, scopes, door) = state.with(|server| {
                let credential = server.clients().authenticated_credential(client_id);
                // Admission already limits this command to an owner. The empty
                // actor is the local owner without a credential, not a socket ID.
                let actor = credential.map_or_default(|credential| credential.id.clone());
                let scopes = credential.map_or_default(|credential| credential.scopes.clone());
                let serving = nix::unistd::geteuid().as_raw();
                let local_owner = credential.is_none()
                    && server
                        .clients()
                        .peer_identity(client_id)
                        .is_some_and(|peer| {
                            matches!(
                                peer.transport,
                                phux_protocol::policy::TransportType::UnixSocket
                            ) && peer.uid == serving
                        });
                let door = server.federation().adopter().share().clone();
                (local_owner, actor, scopes, door)
            });
            let state_dir = crate::telemetry::state_dir();
            if matches!(request, phux_protocol::share::ShareRequest::Changes { .. }) {
                let token = ctx.token.clone();
                let read: crate::share::ShareRead = std::sync::Arc::new(move || door.share_cfg());
                return crate::share::follow_reading(
                    read,
                    &state_dir,
                    &name,
                    request,
                    &token,
                    (local_owner, &actor, &scopes),
                )
                .await;
            }
            match tokio::task::spawn_blocking(move || {
                crate::share::share_with_door(&door, &state_dir, &name, request, &actor)
            })
            .await
            {
                Ok(result) => result,
                Err(join_error) => CommandResult::error(
                    ErrorCode::InternalError,
                    format!("share worker failed: {join_error}"),
                ),
            }
        }
        Command::GetFile {
            host: _,
            path,
            offset,
            max_bytes,
        } => match crate::about::file::read(path, offset, max_bytes).await {
            Ok(chunk) => CommandResult::OkWith(CommandValue::FileChunk(chunk)),
            Err((code, message)) => CommandResult::error(code, message),
        },
        // A known-but-unwired tag of the `#[non_exhaustive]` catalog.
        _ => CommandResult::error(
            ErrorCode::InvalidCommand,
            "command not supported by this server",
        ),
    }
}

async fn dispatch_attach_resource(
    ctx: &CommandContext,
    terminal_id: &ResourceId,
    role: RolePolicy,
    agent_after_seq: Option<u64>,
    size: Option<AttachSize>,
) -> CommandResult {
    // A deferring kind's content subscription waits for STREAM_BIND. Kind
    // resolution precedes routing.
    let kind = ctx.state.with(|s| {
        s.idspace
            .resource_from_wire(terminal_id)
            .and_then(|core| s.resources().handle(core))
            .map(|handle| handle.kind)
    });
    if let Some(kind) = kind
        && !crate::id_bridge::client_decodes(&ctx.client_caps, kind)
    {
        return undecodable_kind(crate::id_bridge::wire_kind(kind));
    }
    let defers = kind.is_some_and(crate::runtime::apps::defers_stream_bootstrap);
    if ctx.defer_subscription && defers {
        let result =
            subscribe_deferred_attach(&ctx.state, ctx.client_id, terminal_id, &ctx.out_tx, role)
                .await;
        // Its first screen waits for STREAM_BIND, so the size still leads it.
        if result == CommandResult::Ok {
            apply_attach_size(ctx, terminal_id, role, size);
        }
        result
    } else {
        handle_attach_terminal(ctx, terminal_id, role, agent_after_seq, size).await
    }
}

/// `ATTACH_RESOURCE` of a kind the connection's `HELLO` did not list: the
/// client could not decode its stream. The connection stays.
pub(super) fn undecodable_kind(kind: phux_protocol::ids::ResourceKind) -> CommandResult {
    CommandResult::Error {
        code: ErrorCode::CodecUnavailable,
        message: format!(
            "this connection's HELLO does not list the {} resource kind, so it cannot consume its stream",
            kind.as_str()
        ),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "dispatch_live_tests.rs"]
mod live_tests;
