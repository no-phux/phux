//! The guard's third outcome, Hold (ADR-0128, `docs/agents.md#safety`): for
//! a request [`super::enforce`] admitted, whether a verb it needs is
//! reachable only through a holding clause (`?signal`, `?terminate`, or
//! `?input` on a control selector). A held command waits for a decision; a
//! held verb on any other frame is refused.

use phux_protocol::ids::ApprovalId;
use phux_protocol::kinds::Classification;
use phux_protocol::wire::frame::FrameKind;

use super::enforce::{Need, Request, classify, needs_for};
use crate::state::{PendingApproval, ServerState};

/// What the guard does with a request the grant admits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Run it now.
    Run,
    /// Hold the command for a decision; its `COMMAND_RESULT` is deferred.
    Hold,
}

/// The held command's own verbs on every subject it names; `None` if no
/// approval matches. A decider needs them un-held: only someone who could
/// run the action may release it.
pub(super) fn held_action_needs(s: &ServerState, request: Request<'_>) -> Option<Vec<Need>> {
    let pending = decided_approval(s, request)?;
    let command = Request::Command(&pending.command);
    let Classification::Allow { verbs, subject } = classify(command) else {
        return None;
    };
    needs_for(s, pending.requester, subject, verbs, command)
}

/// The pending approval a `phux.approval.decide/v1/<id>` write names.
fn decided_approval<'s>(s: &'s ServerState, request: Request<'_>) -> Option<&'s PendingApproval> {
    let Request::Frame(FrameKind::SetMetadata { key, .. }) = request else {
        return None;
    };
    s.pending_approval(ApprovalId::from_decide_key(key)?)
}
