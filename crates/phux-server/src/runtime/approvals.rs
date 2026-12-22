//! Held commands (ADR-0128, `docs/agents.md#safety`). A held command waits
//! on the requester's own connection and, when approved, runs exactly as the
//! requester's dispatch would have, rechecked against the requester's grant;
//! the approver's grant is never used to run anything.

use std::time::Duration;

use phux_core::SessionKey;
use phux_protocol::ids::ApprovalId;
use phux_protocol::wire::frame::{
    APPROVAL_APPROVE, APPROVAL_DECIDE_KEY_PREFIX, APPROVAL_DENY, ApprovalOutcome, Command,
    CommandResult, ErrorCode, FrameKind, Scope,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;

use super::commands::CommandContext;
use crate::state::{ClientId, Decision, HoldRefusal, OpenedApproval, Outbound, SharedState};

/// Why an approved session end did not run.
const SESSION_CHANGED: &str =
    "a pane moved to another session while this waited; the approval was for the session it was in";

/// How a held command's wait ended.
enum Ending {
    Decided(Decision),
    Expired,
    /// The connection closed or the approval was withdrawn: nobody is owed
    /// a result.
    Gone,
}

/// Hold `command`: open its approval and spawn the waiter that ends it. The
/// `COMMAND_RESULT` is deferred; a refusal to hold answers at once.
pub(super) async fn hold_command(
    ctx: CommandContext,
    waiters: &mut JoinSet<()>,
    request_id: u32,
    command: Command,
) {
    // A keyed retry is never held twice: a key that already has an answer
    // replays it, and a repeat of a pending hold joins it.
    if let Some(result) = super::keyed_ops::prior_answer(&ctx.state, &command).await {
        crate::runtime::reply::send(&ctx.out_tx, request_id, result).await;
        return;
    }
    match ctx
        .state
        .with_mut(|s| s.join_approval(ctx.client_id, &command))
    {
        Ok(Some((id, decision))) => {
            waiters.spawn_local(wait_joined(ctx, request_id, command, id, decision));
            return;
        }
        Err(refusal) => {
            let (code, message) = refusal_reply(refusal);
            reply(&ctx.out_tx, request_id, code, message).await;
            return;
        }
        Ok(None) => {}
    }
    let opened = ctx
        .state
        .with_mut(|s| s.open_approval(ctx.client_id, &command));
    match opened {
        Ok(opened) => {
            waiters.spawn_local(wait_for_decision(ctx, request_id, command, opened));
        }
        Err(refusal) => {
            let (code, message) = refusal_reply(refusal);
            reply(&ctx.out_tx, request_id, code, message).await;
        }
    }
}

const fn refusal_reply(refusal: HoldRefusal) -> (ErrorCode, &'static str) {
    match refusal {
        HoldRefusal::TooManyPending => (
            ErrorCode::ResourceExhausted,
            "too many actions awaiting approval",
        ),
        HoldRefusal::ServerFull => (
            ErrorCode::ResourceExhausted,
            "too many actions awaiting approval on this server",
        ),
        HoldRefusal::NoRandomness => (ErrorCode::InternalError, "could not mint an approval id"),
    }
}

async fn wait_for_decision(
    ctx: CommandContext,
    request_id: u32,
    command: Command,
    opened: OpenedApproval,
) {
    let OpenedApproval {
        id,
        mut decision,
        ttl,
        ends,
    } = opened;
    // However the wait ends (the connection closing aborts this task), a
    // still-pending approval is withdrawn. After any other ending the
    // approval is already closed and this does nothing.
    let _withdraw = WithdrawOnDrop {
        state: ctx.state.clone(),
        id,
    };
    let ending = await_ending(&ctx, id, ttl, &mut decision).await;
    finish(&ctx, request_id, command, (id, &ends), ending).await;
}

/// A request that joined a pending hold: it waits for the same decision,
/// and the hold's own waiter owns the expiry and the withdrawal.
async fn wait_joined(
    ctx: CommandContext,
    request_id: u32,
    command: Command,
    id: ApprovalId,
    mut decision: oneshot::Receiver<Decision>,
) {
    // However the waiter ends (the connection closing aborts this task), its
    // count against the per-connection bound is released.
    let _release = ReleaseJoinOnDrop {
        state: ctx.state.clone(),
        requester: ctx.client_id,
    };
    let ending = tokio::select! {
        biased;
        decided = &mut decision => decided.map_or(Ending::Gone, Ending::Decided),
        () = ctx.token.cancelled() => Ending::Gone,
    };
    // Only keyed commands join, and none of those ends a session by its panes.
    finish(&ctx, request_id, command, (id, &[]), ending).await;
}

/// Answer the requester as the ending says: run the approved command, or
/// refuse it with the reason. A keyed command that two waiters approved
/// runs once; L20's dedupe answers the other.
async fn finish(
    ctx: &CommandContext,
    request_id: u32,
    command: Command,
    (id, ends): (ApprovalId, &[SessionKey]),
    ending: Ending,
) {
    let refusal = match ending {
        Ending::Decided(Decision::Approve) => {
            return run_approved(ctx, request_id, command, id, ends).await;
        }
        Ending::Gone => return,
        Ending::Decided(Decision::Deny) => "approval denied",
        Ending::Decided(Decision::TerminalGone) => "terminal gone",
        Ending::Expired | Ending::Decided(Decision::Expired) => "approval expired",
    };
    reply(
        &ctx.out_tx,
        request_id,
        ErrorCode::PermissionDenied,
        refusal,
    )
    .await;
}

async fn await_ending(
    ctx: &CommandContext,
    id: ApprovalId,
    ttl: Duration,
    decision: &mut oneshot::Receiver<Decision>,
) -> Ending {
    // A decision already delivered wins over a cancellation observed at the
    // same poll: the approval was journaled, so the command runs once (its
    // re-authorization still refuses a revoked requester).
    tokio::select! {
        biased;
        decided = &mut *decision => decided.map_or(Ending::Gone, Ending::Decided),
        () = ctx.token.cancelled() => Ending::Gone,
        () = tokio::time::sleep(ttl) => expire_or_take(&ctx.state, id, decision).await,
    }
}

/// The TTL elapsed: expire the approval, unless a decision took it first,
/// in which case that decision is already on its way.
async fn expire_or_take(
    state: &SharedState,
    id: ApprovalId,
    decision: &mut oneshot::Receiver<Decision>,
) -> Ending {
    let expired = state.with_mut(|s| s.close_approval(id, ApprovalOutcome::Expired, None));
    if let Some(pending) = expired {
        // Joined waiters hear the expiry too.
        pending.deliver(Decision::Expired);
        return Ending::Expired;
    }
    decision.await.map_or(Ending::Gone, Ending::Decided)
}

/// Run an approved command once, as the requester, after classifying it
/// again under the requester's current grant and topology. A Terminal that
/// moved out of the grant since, or a grant revoked since, is refused. So is
/// an end of a session other than `ends`, the ones the approver was shown.
async fn run_approved(
    ctx: &CommandContext,
    request_id: u32,
    command: Command,
    id: ApprovalId,
    ends: &[SessionKey],
) {
    let refusal = ctx.state.with(|s| {
        if crate::policy::authorize_command(s, ctx.client_id, &command).is_err() {
            Some((ErrorCode::PermissionDenied, "permission denied"))
        } else if crate::policy::sessions_ended_through_panes(s, &command) != ends {
            Some((ErrorCode::PreconditionFailed, SESSION_CHANGED))
        } else {
            None
        }
    });
    if let Some((code, message)) = refusal {
        crate::audit::emit(
            crate::audit::Kind::CommandRefused,
            ctx.state.with(|s| s.audit_actor(ctx.client_id)),
            crate::audit::command_name(&command),
            crate::audit::command_target(&command),
            crate::audit::Outcome::Denied,
            serde_json::json!({"id":id.to_string(),"phase":"recheck"}),
        );
        reply(&ctx.out_tx, request_id, code, message).await;
        return;
    }
    // Holdable commands (SIGNAL, TERMINATE, document INPUT) never route to
    // the input lane or the bulk worker: the shared route says the handler,
    // as it would for the same command unheld.
    debug_assert_eq!(
        crate::runtime::connections::route(&command, ctx.input_lane.as_ref()),
        crate::runtime::connections::Route::Handler
    );
    super::commands::dispatch_command(ctx, request_id, command, Some(id)).await;
}

/// The deferred result waits for mailbox capacity rather than being
/// dropped; a closed connection is owed nothing.
async fn reply(out_tx: &mpsc::Sender<Outbound>, request_id: u32, code: ErrorCode, message: &str) {
    super::reply::send(out_tx, request_id, CommandResult::error(code, message)).await;
}

struct ReleaseJoinOnDrop {
    state: SharedState,
    requester: ClientId,
}

impl Drop for ReleaseJoinOnDrop {
    fn drop(&mut self) {
        self.state.with_mut(|s| s.release_joined(self.requester));
    }
}

struct WithdrawOnDrop {
    state: SharedState,
    id: ApprovalId,
}

impl Drop for WithdrawOnDrop {
    fn drop(&mut self) {
        let _ = self
            .state
            .with_mut(|s| s.close_approval(self.id, ApprovalOutcome::Withdrawn, None));
    }
}

/// Whether a `SET_METADATA` is a decision the server intercepts.
pub(super) fn is_decision(scope: &Scope, key: &str) -> bool {
    matches!(scope, Scope::Global) && key.starts_with(APPROVAL_DECIDE_KEY_PREFIX)
}

/// `SET_METADATA { Global, "phux.approval.decide/v1/<id>" }`: end one held
/// action. The dispatch guard already judged the decider; this ends the
/// approval once, journaled with the decider as actor, and hands the
/// decision to the requester's waiter. Nothing is stored under the key.
pub(super) async fn decide(
    state: &SharedState,
    client_id: ClientId,
    request_id: u32,
    key: &str,
    value: &[u8],
    out_tx: &mpsc::Sender<Outbound>,
    credential_details: bool,
) {
    let Some((id, decision)) = parse_decision(key, value) else {
        refuse(
            out_tx,
            request_id,
            ErrorCode::InvalidCommand,
            "malformed approval decision",
        )
        .await;
        return;
    };
    let credential_request = state.with(|s| {
        s.pending_approval(id)
            .is_some_and(|pending| matches!(pending.command, Command::Credentials { .. }))
    });
    if decision == Decision::Approve && credential_request && !credential_details {
        refuse(out_tx, request_id, ErrorCode::Unsupported, "review the exact 1Password references and provider identity in a supported client before approving; unattended credential approval is disabled").await;
        return;
    }
    let pending = state.with_mut(|s| s.close_approval(id, decision.outcome(), Some(client_id)));
    match pending {
        Some(pending) => pending.deliver(decision),
        None => {
            refuse(
                out_tx,
                request_id,
                ErrorCode::PermissionDenied,
                "no pending approval",
            )
            .await;
        }
    }
}

fn parse_decision(key: &str, value: &[u8]) -> Option<(ApprovalId, Decision)> {
    let id = ApprovalId::from_decide_key(key)?;
    let decision = match value {
        APPROVAL_APPROVE => Decision::Approve,
        APPROVAL_DENY => Decision::Deny,
        _ => return None,
    };
    Some((id, decision))
}

/// A refused decision's correlated `ERROR`.
async fn refuse(out_tx: &mpsc::Sender<Outbound>, request_id: u32, code: ErrorCode, message: &str) {
    let _ = out_tx
        .send(Outbound::Frame(FrameKind::Error {
            request_id: Some(request_id),
            code,
            message: message.to_owned(),
        }))
        .await;
}

/// Withdraw every action `client` holds; its connection is closing.
pub(super) fn withdraw(state: &SharedState, client: ClientId) {
    let _ = state.with_mut(|s| s.withdraw_approvals(client));
    state.with_mut(|s| s.credentials.disconnect(client));
}
