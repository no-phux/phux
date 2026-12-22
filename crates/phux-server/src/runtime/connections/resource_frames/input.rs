//! Attached input admission, shared with the Terminal's execution-time
//! recheck. The latter holds the state lock through delivery after a lane wait.

use phux_protocol::wire::frame::{ErrorCode, FrameKind};

use crate::runtime::apps::{FrameAdmission, app_for};
use crate::state::{ClientId, Outbound, ResolvedOwned, ServerState};

/// Resolve and recheck attached input while the caller holds the delivery
/// lock. No app or engine is selected here.
pub(in crate::runtime) fn attached_input_resource(
    s: &ServerState,
    client: ClientId,
    wire: &phux_protocol::ids::ResourceId,
) -> Option<(phux_core::ids::ResourceId, crate::resource::ResourceHandle)> {
    if !input_connection_live(s, client) {
        return None;
    }
    let crate::state::Resolved::Local(local) = s.resolve_resource(wire) else {
        return None;
    };
    attached_input_allowed(s, client, local.id).then(|| (local.id, local.handle.clone()))
}

/// Count `frame` as use of the client's view, then whether it may go on to
/// what it names. Policy has already authorized it.
pub(super) fn admit(
    s: &mut ServerState,
    client: ClientId,
    resolved: &ResolvedOwned,
    frame: &FrameKind,
) -> bool {
    let local = match resolved {
        ResolvedOwned::Local(local) => local,
        ResolvedOwned::Remote(_) => return true,
        ResolvedOwned::Unknown => {
            note_activity(s, client, frame);
            return true;
        }
    };
    let admission = app_for(local.handle.kind).frame_admission(frame);
    // Using a view changes its active-size vote even when a lease,
    // retained exit, or guardian blocks delivery, so activity precedes
    // these delivery checks.
    if matches!(admission, FrameAdmission::AttachedInput) {
        note_activity(s, client, frame);
    }
    match admission {
        FrameAdmission::Unrestricted => true,
        FrameAdmission::Subscription => {
            input_connection_live(s, client)
                && s.resources().subscribers_for(local.id).contains(&client)
        }
        FrameAdmission::AttachedInput => {
            input_connection_live(s, client) && attached_input_allowed(s, client, local.id)
        }
    }
}

/// Structured input changes the active view independently of delivery
/// admission. Remote and unknown ids retain the same activity accounting.
pub(super) fn note_activity(s: &mut ServerState, client: ClientId, frame: &FrameKind) {
    use phux_protocol::input::{focus::FocusEvent, mouse::MouseAction};
    let used = match frame {
        FrameKind::InputKey { .. } | FrameKind::InputPaste { .. } => true,
        FrameKind::InputFocus { event, .. } => matches!(event, FocusEvent::Gained),
        FrameKind::InputMouse { event, .. } => matches!(event.action, MouseAction::Press),
        _ => false,
    };
    if used {
        crate::runtime::commands::terminal::note_client_activity(s, client);
    }
}

/// Revocation precedes resource lookup and every other input check.
pub(in crate::runtime) fn input_connection_live(s: &ServerState, client: ClientId) -> bool {
    !s.connection_revoked(client)
}

/// Keep the original order: native guardian, retained exit, subscription,
/// then input lease. Neither a lease nor kind refusal may bypass membership.
pub(in crate::runtime) fn attached_input_allowed(
    s: &ServerState,
    client: ClientId,
    resource: phux_core::ids::ResourceId,
) -> bool {
    if s.native_owned_terminal(resource) {
        if let Some(out) = s.client_mailbox(client) {
            let _ = out.try_send(Outbound::Frame(FrameKind::Error {
                request_id: None,
                code: ErrorCode::InputNotWritten,
                message: "SDK-owned guardian refuses terminal input; use native agent commands"
                    .to_owned(),
            }));
        }
        return false;
    }
    if s.retained().exit(resource).is_some() {
        return false;
    }
    if !s.resources().subscribers_for(resource).contains(&client) {
        return false;
    }
    !s.leases().blocked(resource, client)
}
