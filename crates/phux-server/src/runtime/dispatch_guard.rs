//! Turns a [`crate::policy::enforce`] denial into the reply
//! `docs/remote.md#who-can-do-what` asks for: a correlated frame or
//! command gets its correlated `PERMISSION_DENIED`; an uncorrelated one is
//! dropped with at most one `ERROR` per second; the connection stays up. The
//! reply names no subject and no rule, except that a watch of a window or
//! display the caller could otherwise see names the class grant it lacks
//! (`docs/authority.md`).

use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{
    Command, CommandResult, DirectoryErrorCode, DirectoryListingError, ErrorCode, FrameKind,
    MoveError, MoveResult, PathErrorCode, PathQueryError, SpawnError, SpawnResult,
};

use crate::state::{ClientId, Outbound, SharedState};

/// The one refusal message: no subject, no rule.
const DENIED: &str = "permission denied";

/// Guard a decoded frame after HELLO; `true` means refused and dropped.
/// `HELLO` (a duplicate closes elsewhere) and `COMMAND` (guarded by
/// [`guard_command`]) pass through.
pub(super) async fn refuse_frame(
    state: &SharedState,
    client_id: ClientId,
    frame: &FrameKind,
    negotiated: bool,
    out_tx: &tokio::sync::mpsc::Sender<Outbound>,
) -> bool {
    if !negotiated || matches!(frame, FrameKind::Hello { .. } | FrameKind::Command { .. }) {
        return false;
    }
    if state
        .with(|s| crate::policy::authorize_frame(s, client_id, frame))
        .is_ok()
    {
        audit_frame(state, client_id, frame, crate::audit::Outcome::Allowed);
        return false;
    }
    // Audited when answered: correlated, or at most once a second for the
    // uncorrelated rest, so denied keystrokes cannot flood the log.
    if let Some(reply) = frame_refusal(state, client_id, frame) {
        audit_frame(state, client_id, frame, crate::audit::Outcome::Denied);
        let _ = out_tx.send(Outbound::Frame(reply)).await;
    }
    true
}

/// Audit a guarded frame: every refusal, and an admitted one only when it
/// changes state and is not input or a resize.
fn audit_frame(
    state: &SharedState,
    client_id: ClientId,
    frame: &FrameKind,
    outcome: crate::audit::Outcome,
) {
    use phux_protocol::kinds::{self, Verb};
    if !crate::audit::enabled() {
        return;
    }
    let method = kinds::frame_method(frame.type_byte());
    let allowed = outcome == crate::audit::Outcome::Allowed;
    let routine = method
        .is_none_or(|method| !method.mutating() || method.verbs().contains(Verb::Input))
        || matches!(frame, FrameKind::ResizeTerminal { .. });
    if allowed && routine {
        return;
    }
    let kind = if allowed {
        crate::audit::Kind::Command
    } else {
        crate::audit::Kind::CommandRefused
    };
    let actor = state.with(|s| s.audit_actor(client_id));
    crate::audit::emit(
        kind,
        actor,
        method.map_or("FRAME", |method| method.name),
        None,
        outcome,
        serde_json::json!({ "client": client_id.0 }),
    );
}

/// Audit a guarded command. Input, input-lease (audited as `input.lease`), waits
/// for a written file, which a client repeats for as long as it shows it,
/// and producer output commands are not recorded when admitted; file
/// transfers are recorded per chunk without their bytes.
fn audit_command(
    state: &SharedState,
    client_id: ClientId,
    command: &Command,
    outcome: crate::audit::Outcome,
) {
    use crate::audit::{Kind, Outcome};
    let denied = outcome == Outcome::Denied;
    let routine = matches!(
        command,
        Command::ApplyInput { .. }
            | Command::RouteInput { .. }
            | Command::SendDocumentInput { .. }
            | Command::AppendResourceOutput { .. }
            | Command::AcquireInput { .. }
            | Command::ReleaseInput { .. }
            // Audited as `forward.open` and `forward.close`, never per chunk;
            // ssh-agent forwarding as `forward.agent.offer` and `.sign`.
            | Command::Forward { .. }
            | Command::Checkout {
                request: phux_protocol::checkout::CheckoutRequest::Wait { .. },
                ..
            }
            // Audited as `open_url`, with the link's host.
            | Command::OpenUrl { .. }
    );
    if (routine && !denied) || !crate::audit::enabled() {
        return;
    }
    let mut target = crate::audit::command_target(command);
    let mut detail = serde_json::json!({ "client": client_id.0 });
    let kind = match command {
        Command::GetFile {
            host,
            path,
            offset,
            max_bytes,
        } => {
            target = Some(
                host.as_ref()
                    .map_or_else(|| path.clone(), |host| format!("{host}:{path}")),
            );
            detail["offset"] = (*offset).into();
            detail["max_bytes"] = (*max_bytes).into();
            Kind::FileGet
        }
        Command::PutFile {
            extension,
            offset,
            data,
            final_chunk,
            ..
        } => {
            detail["extension"] = extension.as_str().into();
            detail["offset"] = (*offset).into();
            detail["bytes"] = data.len().into();
            detail["final"] = (*final_chunk).into();
            Kind::FilePut
        }
        _ => Kind::Command,
    };
    let kind = if denied { Kind::CommandRefused } else { kind };
    let foldable = !phux_protocol::kinds::command_rule(command)
        .verb_set()
        .mutates();
    let (actor, client_name) = state.with(|s| {
        (
            s.audit_actor(client_id),
            s.client_name(client_id).map(str::to_owned),
        )
    });
    crate::audit::record_with_client(
        crate::audit::Entry {
            kind,
            actor,
            action: crate::audit::command_name(command).to_owned(),
            target,
            outcome,
            detail,
        },
        client_name,
        foldable,
    );
}

/// What the command guard decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Guarded {
    /// Dispatch it now.
    Admitted,
    /// Hold it for a decision (ADR-0128); its result is deferred.
    Held,
    /// Refused; its `COMMAND_RESULT` has been sent.
    Refused,
}

/// Guard a nested command above the input lane, the bulk worker, every
/// handler, and every satellite relay.
pub(super) async fn guard_command(
    state: &SharedState,
    client_id: ClientId,
    request_id: u32,
    command: &Command,
    out_tx: &tokio::sync::mpsc::Sender<Outbound>,
) -> Guarded {
    match state.with(|s| crate::policy::authorize_command(s, client_id, command)) {
        Ok(crate::policy::Admission::Run) => {
            if share_bulk_hold(state, client_id, command) {
                return Guarded::Held;
            }
            audit_command(state, client_id, command, crate::audit::Outcome::Allowed);
            return Guarded::Admitted;
        }
        // `open_approval` audits the hold.
        Ok(crate::policy::Admission::Hold) => return Guarded::Held,
        Err(denial) => {
            audit_command(state, client_id, command, crate::audit::Outcome::Denied);
            // R08: an organization command is refused in its own shape,
            // naming a verb it lacked; every other command keeps the error.
            let result = if command.is_organization() {
                CommandResult::Refused(phux_protocol::wire::frame::Refusal::Unauthorized {
                    verb: denial
                        .verbs
                        .iter()
                        .next()
                        .unwrap_or(phux_protocol::kinds::Verb::Inventory),
                })
            } else {
                CommandResult::Error {
                    code: ErrorCode::PermissionDenied,
                    message: watch_class(denial).map_or_else(
                        || DENIED.to_owned(),
                        |class| {
                            state.with(|s| {
                                crate::policy::filter::watch_refusal(s, client_id, class, None)
                            })
                        },
                    ),
                }
            };
            crate::runtime::commands::document::audit::record_refusal(
                state, client_id, command, &result,
            );
            crate::runtime::reply::send(out_tx, request_id, result).await;
        }
    }
    Guarded::Refused
}

/// A share removal past the bulk-delete rail is a held action (ADR-0128).
/// `phux share confirm` releases it through the same approval the other
/// held verbs use. The approved command runs later without this check.
fn share_bulk_hold(state: &SharedState, client_id: ClientId, command: &Command) -> bool {
    // A share removal is the only command that consults share limits.
    // Every other command, including on a server with no share reader,
    // must run. Reading config here held get-state and session kill.
    let Command::Share {
        request: phux_protocol::share::ShareRequest::Rm { .. },
        ..
    } = command
    else {
        return false;
    };
    let door = state.with(|server| server.federation().adopter().share().clone());
    let cfg = if door.has_live_reader() {
        match door.share_cfg() {
            Ok(cfg) => cfg,
            Err(error) => {
                tracing::warn!("{error}");
                return true;
            }
        }
    } else {
        state.with(|server| server.config().server_env.share.clone())
    };
    let key = state.with(|server| {
        let principal = server
            .connection_grant(client_id)
            .map(|grant| grant.principal().clone());
        crate::share::guard_rail_key(
            principal.as_ref().map(crate::policy::principal_name),
            client_id.0,
        )
    });
    crate::share::hold_share_rm(
        command,
        &key,
        cfg.bulk_delete_limit,
        cfg.bulk_delete_window_secs,
    )
}

/// The class a refused watch of a window or display names, if it was one.
fn watch_class(denial: crate::policy::Denial) -> Option<phux_protocol::wire::frame::ControlClass> {
    use phux_protocol::wire::frame::ControlClass;
    ControlClass::ALL
        .into_iter()
        .find(|class| class.guards_observe() && class.name() == denial.subject)
}

/// Guard a QUIC Terminal-stream bind: `OBSERVE` on the bound Terminal.
/// Returns `true` when refused; the caller resets the stream.
pub(super) async fn refuse_stream_bind(
    state: &SharedState,
    client_id: ClientId,
    terminal_id: &WireResourceId,
    out_tx: &tokio::sync::mpsc::Sender<Outbound>,
) -> bool {
    if state
        .with(|s| crate::policy::authorize_stream_bind(s, client_id, terminal_id))
        .is_ok()
    {
        return false;
    }
    if state.with_mut(|s| s.admit_denial_error(client_id)) {
        let _ = out_tx.send(Outbound::Frame(denied(None))).await;
    }
    true
}

/// The reply a refused frame gets, if any.
fn frame_refusal(state: &SharedState, client_id: ClientId, frame: &FrameKind) -> Option<FrameKind> {
    if let Some(reply) = native_refusal(frame) {
        return Some(reply);
    }
    if let Some(request_id) = request_id_of(frame) {
        return Some(denied(Some(request_id)));
    }
    // ATTACH has no request id, but its sender waits for an answer.
    if matches!(frame, FrameKind::Attach { .. }) {
        return Some(denied(None));
    }
    state
        .with_mut(|s| s.admit_denial_error(client_id))
        .then(|| denied(None))
}

/// The frame's own reply in its refusal form, where it has one.
fn native_refusal(frame: &FrameKind) -> Option<FrameKind> {
    match frame {
        FrameKind::SpawnResource { request_id, .. } => Some(FrameKind::ResourceSpawned {
            request_id: *request_id,
            result: SpawnResult::Err(SpawnError::SpawnFailed(DENIED.to_owned())),
        }),
        FrameKind::MoveResource { request_id, .. } => Some(FrameKind::ResourceMoved {
            request_id: *request_id,
            result: MoveResult::Err(MoveError::MoveFailed(DENIED.to_owned())),
        }),
        FrameKind::ListDirectory {
            request_id, path, ..
        } => Some(FrameKind::DirectoryListing {
            request_id: *request_id,
            result: Err(DirectoryListingError {
                path: path.clone(),
                code: DirectoryErrorCode::PermissionDenied,
                message: DENIED.to_owned(),
            }),
        }),
        // A permission refusal is a `PATH_RESULTS`, never an ERROR.
        FrameKind::PathQuery {
            request_id, root, ..
        } => Some(FrameKind::PathResults {
            request_id: *request_id,
            result: Err(PathQueryError {
                root: root.clone(),
                code: PathErrorCode::PermissionDenied,
                message: DENIED.to_owned(),
            }),
        }),
        _ => None,
    }
}

/// The request id of a correlated client frame whose reply has no refusal
/// form of its own, so the correlated `ERROR` is its refusal.
const fn request_id_of(frame: &FrameKind) -> Option<u32> {
    match frame {
        FrameKind::GetMetadata { request_id, .. }
        | FrameKind::SetMetadata { request_id, .. }
        | FrameKind::DeleteMetadata { request_id, .. }
        | FrameKind::ListMetadata { request_id, .. } => Some(*request_id),
        _ => None,
    }
}

fn denied(request_id: Option<u32>) -> FrameKind {
    FrameKind::Error {
        request_id,
        code: ErrorCode::PermissionDenied,
        message: DENIED.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A denied `PATH_QUERY` gets its own correlated refusal, so the picker
    /// that sent it resolves instead of waiting on a reply.
    #[test]
    fn denied_path_query_answers_with_permission_denied_path_results() {
        let frame = FrameKind::PathQuery {
            request_id: 42,
            root: "/srv".to_owned(),
            query: "x".to_owned(),
            recursive: true,
            host: None,
        };
        assert_eq!(
            native_refusal(&frame),
            Some(FrameKind::PathResults {
                request_id: 42,
                result: Err(PathQueryError {
                    root: "/srv".to_owned(),
                    code: PathErrorCode::PermissionDenied,
                    message: DENIED.to_owned(),
                }),
            })
        );
    }
}

#[cfg(test)]
mod live_limit {
    use phux_protocol::share::ShareRequest;
    use phux_protocol::wire::frame::Command;

    #[test]
    fn a_live_bulk_limit_holds_the_removal() {
        let state = crate::state::SharedState::new();
        let door = state.with(|server| server.federation().adopter().share().clone());
        let cfg = phux_config::ShareCfg {
            bulk_delete_limit: 0,
            ..phux_config::ShareCfg::default()
        };
        door.set_config_reader(move || Ok((cfg.clone(), Vec::new())));
        let command = Command::Share {
            name: "notes".to_owned(),
            request: ShareRequest::Rm {
                path: "note".to_owned(),
                base_rev: None,
            },
        };
        assert!(
            super::share_bulk_hold(&state, crate::state::ClientId(7), &command),
            "a live limit of 0 must hold the removal"
        );
    }

    #[test]
    fn a_non_share_command_is_not_held_without_a_reader() {
        let state = crate::state::SharedState::new();
        let command = Command::GetState {
            scope: phux_protocol::wire::frame::StateScope::Server,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let started = std::time::Instant::now();
        let held = runtime.block_on(async {
            super::share_bulk_hold(&state, crate::state::ClientId(3), &command)
        });
        assert!(!held, "a non-share command was held");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "the check waited {:?}",
            started.elapsed()
        );
    }
}
