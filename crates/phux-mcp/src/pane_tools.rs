//! In-process pane-shaping tools (`phux_spawn`, `phux_signal`, `phux_tag`,
//! `phux_rename`, the spatial edits) over the `phux-client` functions the CLI
//! verbs call; `crate::goldens` pins every document.

use std::path::Path;

use phux_client::agent::document::V1;
use phux_client::attach::connection::Connection;
use phux_client::layout::SplitDir;
use phux_client::selector::format_terminal_id;
use phux_client::spatial::{Direction, SpatialError, SpatialOp};
use phux_client::spawn::{PlacedSpawn, PlacedSpawnError};
use phux_protocol::ids::{GroupId, IdempotencyKey, ResourceId, SatelliteHost};
use phux_protocol::wire::frame::{FrameKind, SpawnError, SpawnResource, SpawnResult};
use serde_json::{Value, json};

use phux_client::pane_requests::{
    InsertPaneRequest, MovePaneRequest, RenameRequest, SpawnRequest, SwapPaneRequest, TagAction,
    TagRequest,
};

use crate::cli_tools::typed_args;
use crate::tools::{
    ToolError, contract_error, incomplete_view_miss, parse_selector, refusal_error, socket_arg,
    transport_error, warn_partial_view,
};

pub(crate) mod document;
mod signal;
pub(crate) use signal::signal;

/// The split ratio the CLI defaults `--ratio` to.
const DEFAULT_RATIO: f32 = 0.5;

/// `ratio` as the CLI parsed it: the argument's decimal text read as `f32`,
/// so an in-process call carries the exact value `--ratio N` used to.
fn cli_ratio(ratio: Option<f64>) -> Result<f32, ToolError> {
    ratio.map_or(Ok(DEFAULT_RATIO), |value| {
        value
            .to_string()
            .parse::<f32>()
            .map_err(|err| ToolError::new(format!("`ratio` is not a float: {err}")))
    })
}

// -----------------------------------------------------------------------------
// spawn
// -----------------------------------------------------------------------------

/// One validated `phux_spawn` request.
struct Spawn {
    target: Option<String>,
    satellite: Option<String>,
    split: SplitDir,
    ratio: f32,
    cwd: Option<String>,
    command: Vec<String>,
    retain_secs: Option<u32>,
    idempotency_key: Option<IdempotencyKey>,
}

impl Spawn {
    fn parse(args: &Value) -> Result<Self, ToolError> {
        let request: SpawnRequest = typed_args(args)?;
        let idempotency_key = request
            .idempotency_key
            .as_deref()
            .map(idempotency_key)
            .transpose()?;
        if request.target.is_some() && request.satellite.is_some() {
            return Err(ToolError::new("`target` conflicts with `satellite`"));
        }
        let placed = request.split.is_some() || request.ratio.is_some();
        if request.target.is_none() && placed {
            return Err(ToolError::new("`split` and `ratio` require `target`"));
        }
        Ok(Self {
            target: request.target,
            satellite: request.satellite,
            split: request.split.unwrap_or(Direction::Horizontal).wire(),
            ratio: cli_ratio(request.ratio)?,
            cwd: request.cwd,
            command: if request.display == Some(true) {
                phux_client::app::display_argv(
                    &crate::cli_adapter::phux_program().to_string_lossy(),
                    &request.command,
                )
            } else {
                request.command
            },
            retain_secs: request.retain_secs,
            idempotency_key,
        })
    }

    /// The `SPAWN_RESOURCE` frame `phux spawn` builds for the same flags.
    fn frame(&self, owner_terminal: Option<ResourceId>) -> FrameKind {
        let durable = self.retain_secs.is_some() || self.idempotency_key.is_some();
        FrameKind::SpawnResource {
            request_id: 1,
            // v0.1 servers expose the single default group.
            group: GroupId::new(1),
            command: (!self.command.is_empty()).then(|| self.command.clone()),
            cwd: self.cwd.clone(),
            env: None,
            term: None,
            satellite: self.satellite.clone().map(SatelliteHost::new),
            owner_terminal,
            agent_session: None,
            // A headless spawn has no viewport; the pane takes the server
            // default and is sized by whichever client attaches.
            initial_size: None,
            resource: durable.then(|| {
                Box::new(
                    SpawnResource::default()
                        .with_retain_secs(self.retain_secs)
                        .with_idempotency_key(self.idempotency_key),
                )
            }),
        }
    }
}

/// Parse an `idempotency_key` argument (spawn, signal, kill).
pub(crate) fn idempotency_key(raw: &str) -> Result<IdempotencyKey, ToolError> {
    phux_client::spawn::parse_idempotency_key(raw).map_err(|err| {
        contract_error(
            "invalid_idempotency_key",
            err.to_string(),
            "generate one with `openssl rand -hex 16` and reuse it on every retry of the same \
             request",
            2,
        )
    })
}

/// `phux_spawn` — unplaced spawn or atomic organization create beside a target.
pub(crate) async fn spawn(args: &Value) -> Result<Value, ToolError> {
    let request = Spawn::parse(args)?;
    let socket = socket_arg(args)?;
    // A satellite's panes are not this server's, and a pane id from another
    // server's PHUX_SOCKET is meaningless here.
    let own = request
        .satellite
        .is_none()
        .then(|| phux_client::spawn::own_terminal_id_on(&socket))
        .flatten();
    // An unplaced spawn joins the pane it was started from (when still live).
    let owner_terminal = match own {
        Some(parent) if request.target.is_none() => phux_client::spawn::owner_pane(&socket, parent)
            .await
            .ok()
            .flatten(),
        _ => None,
    };
    let frame = request.frame(owner_terminal);
    let result = match request.target.as_deref() {
        Some(target) => spawn_placed(&socket, frame, target, &request).await?,
        None => {
            phux_client::spawn::spawn_on(&socket, &frame)
                .await
                .map_err(|err| transport_error(&err, &socket, "spawn"))?
                .0
        }
    };
    // An agent's panes fold under the pane it runs in (`phux.parent/v1`).
    if let (SpawnResult::Ok(child), Some(parent)) = (&result, own) {
        let _ = phux_client::spawn::record_parent(&socket, child, parent).await;
    }
    spawn_document(result)
}

async fn spawn_placed(
    socket: &Path,
    frame: FrameKind,
    target: &str,
    request: &Spawn,
) -> Result<SpawnResult, ToolError> {
    let report = |err: PlacedSpawnError| {
        if let PlacedSpawnError::Attach(err) = &err {
            transport_error(err, socket, "spawn")
        } else {
            let (refusal, exit) = err.refusal(target);
            refusal_error(&refusal, exit)
        }
    };
    let placed =
        PlacedSpawn::from_spawn_frame(frame, request.split, request.ratio, None).map_err(report)?;
    let selector = parse_selector(target)?;
    let (result, degradation) = placed.run(socket, &selector, 1).await.map_err(report)?;
    warn_partial_view("spawn", degradation.notices());
    Ok(result)
}

fn spawn_document(result: SpawnResult) -> Result<Value, ToolError> {
    match result {
        SpawnResult::Ok(id) => Ok(phux_client::spawn::spawned_document(&id, false)),
        // A keyed retry inside the server's horizon: the first spawn's pane,
        // already placed by that spawn, so nothing is placed again.
        SpawnResult::Replayed { id, .. } => Ok(phux_client::spawn::spawned_document(&id, true)),
        SpawnResult::Err(SpawnError::IdempotencyConflict) => Err(contract_error(
            "idempotency_conflict",
            "the idempotency key was already used for a different spawn; nothing was spawned",
            "reuse a key only to retry the identical spawn; draw a fresh key for a new one",
            2,
        )),
        SpawnResult::Err(err) => Err(ToolError::new(phux_client::spawn::spawn_error_message(
            &err,
        ))),
        // `SpawnResult` is `#[non_exhaustive]`: version skew.
        _ => Err(ToolError::new(phux_client::explain::unexpected_reply(
            "SPAWN_RESOURCE",
        ))),
    }
}

// -----------------------------------------------------------------------------
// tag
// -----------------------------------------------------------------------------

/// `phux_tag` — read or edit Terminal tags through [`phux_client::tags::apply`],
/// the home `phux tag` calls. Edits are read back from the server, never echoed.
pub(crate) async fn tag(args: &Value) -> Result<Value, ToolError> {
    let TagRequest {
        action,
        target,
        tags,
        ..
    } = typed_args(args)?;
    if action == TagAction::Ls && !tags.is_empty() {
        return Err(ToolError::new("`tags` is not accepted for action `ls`"));
    }
    if action != TagAction::Ls && tags.is_empty() {
        return Err(ToolError::new("`tags` is required for add/rm"));
    }
    let socket = socket_arg(args)?;
    let selector = parse_selector(&target)?;
    let op = match action {
        TagAction::Ls => phux_client::tags::TagOp::List,
        TagAction::Add => phux_client::tags::TagOp::Add(&tags),
        TagAction::Rm => phux_client::tags::TagOp::Remove(&tags),
    };
    let outcome = match phux_client::tags::apply(&socket, &selector, op).await {
        Ok(outcome) => outcome,
        Err(phux_client::tags::TagError::Miss { degradation }) if degradation.is_complete() => {
            return Err(ToolError::new(format!("no such target: {target}")));
        }
        Err(phux_client::tags::TagError::Miss { degradation }) => {
            return Err(incomplete_view_miss(
                &format!("'{target}'"),
                degradation.notices(),
            ));
        }
        Err(phux_client::tags::TagError::WriteRefused { message }) => {
            return Err(ToolError::new(message));
        }
        Err(phux_client::tags::TagError::Agent(err)) => {
            return Err(crate::tools::agent_resolve_error(&err));
        }
        Err(phux_client::tags::TagError::Attach(err)) => return Err(err.into()),
    };
    crate::tools::warn_partial_view("tag", outcome.view.notices());
    let terminals = outcome
        .rows
        .iter()
        .map(|(id, tags)| document::TagRow {
            terminal: format_terminal_id(id),
            tags: tags.clone(),
        })
        .collect();
    Ok(json!(document::TagDocument {
        schema_version: V1,
        action,
        terminals,
    }))
}

// -----------------------------------------------------------------------------
// rename
// -----------------------------------------------------------------------------

/// `phux_rename` — through [`phux_client::session::rename_checked`], the
/// snapshot refusal check, write, and `GET_STATE` ordering barrier
/// `phux rename` uses.
pub(crate) async fn rename(args: &Value) -> Result<Value, ToolError> {
    let RenameRequest {
        session, new_name, ..
    } = typed_args(args)?;
    let socket = socket_arg(args)?;
    let mut conn = Connection::connect(&socket).await?;
    let mut notices = Vec::new();
    let renamed =
        phux_client::session::rename_checked(&mut conn, &session, &new_name, &mut notices).await;
    crate::tools::warn_partial_view("rename", &notices);
    match renamed {
        Ok(()) => {
            conn.shutdown().await;
            Ok(json!(document::RenameDocument {
                schema_version: V1,
                renamed: document::Renamed {
                    from: session,
                    to: new_name,
                },
            }))
        }
        Err(phux_client::session::RenameError::Attach(err)) => {
            drop(conn);
            Err(err.into())
        }
        Err(err) => {
            drop(conn);
            Err(ToolError::new(format!(
                "rename refused for session {}: {}",
                phux_protocol::text::quoted(&session),
                err.reason()
            )))
        }
    }
}

// -----------------------------------------------------------------------------
// insert / move / swap
// -----------------------------------------------------------------------------

/// Which spatial edit a tool performs.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Spatial {
    Insert,
    Move,
    Swap,
}

impl Spatial {
    /// The operation `args` describe, as the CLI verb builds it.
    fn operation(self, args: &Value) -> Result<SpatialOp, ToolError> {
        let direction = |direction: Option<Direction>| direction.unwrap_or(Direction::Horizontal);
        Ok(match self {
            Self::Insert => {
                let request: InsertPaneRequest = typed_args(args)?;
                SpatialOp::Insert {
                    target: request.target,
                    new_pane: request.new_pane,
                    direction: direction(request.direction),
                    ratio: cli_ratio(request.ratio)?,
                }
            }
            Self::Move => {
                let request: MovePaneRequest = typed_args(args)?;
                SpatialOp::Move {
                    source: request.source,
                    target: request.target,
                    direction: direction(request.direction),
                    ratio: cli_ratio(request.ratio)?,
                }
            }
            Self::Swap => {
                let request: SwapPaneRequest = typed_args(args)?;
                SpatialOp::Swap {
                    first: request.first,
                    second: request.second,
                }
            }
        })
    }
}

/// `phux_insert_pane` / `phux_move_pane` / `phux_swap_pane` — through
/// [`phux_client::spatial::run`], the implementation the CLI verbs call.
/// A refusal carries the same stable code the CLI's `--json` error line does.
pub(crate) async fn spatial(args: &Value, edit: Spatial) -> Result<Value, ToolError> {
    let operation = edit.operation(args)?;
    let socket = socket_arg(args)?;
    let mut notices = Vec::new();
    match phux_client::spatial::run(&socket, operation, &mut notices).await {
        Ok(outcome) => Ok(outcome.document),
        Err(SpatialError::Transport(err)) => Err(transport_error(&err, &socket, "layout")),
        Err(SpatialError::Refused(refusal)) => Err(contract_error(
            refusal.code,
            refusal.message,
            refusal.remedy,
            refusal.exit_code,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_split_names_the_divider() {
        for (args, wire) in [
            (json!({ "target": "@1" }), SplitDir::Vertical),
            (
                json!({ "target": "@1", "split": "horizontal" }),
                SplitDir::Vertical,
            ),
            (
                json!({ "target": "@1", "split": "vertical" }),
                SplitDir::Horizontal,
            ),
        ] {
            let split = Spawn::parse(&args).map(|spawn| spawn.split).ok();
            assert_eq!(split, Some(wire), "{args}");
        }
    }

    /// Validation refuses before dialing (the socket cannot exist).
    #[tokio::test]
    async fn malformed_or_dangerous_calls_are_refused_before_any_connection() {
        let socket = "/nonexistent/phux-mcp-pane-tools.sock";
        assert!(
            crate::annotations::require_confirmation(
                "phux_signal",
                &json!({ "target": "@1", "signal": "kill", "socket": socket })
            )
            .is_err(),
            "an unconfirmed kill signal is refused before dispatch"
        );
        let refused = [
            spawn(&json!({ "target": "@1", "satellite": "edge", "socket": socket })).await,
            spawn(&json!({ "split": "vertical", "socket": socket })).await,
            spawn(&json!({ "retain_secs": 86_401, "socket": socket })).await,
            tag(&json!({ "action": "ls", "target": "@1", "tags": ["x"], "socket": socket })).await,
            tag(&json!({ "action": "add", "target": "@1", "socket": socket })).await,
            spatial(
                &json!({ "source": "@1", "target": "@2", "extra": true, "socket": socket }),
                Spatial::Move,
            )
            .await,
            spatial(
                &json!({ "first": "@1", "second": "@2", "direction": "vertical" }),
                Spatial::Swap,
            )
            .await,
        ];
        for result in refused {
            let err = result.expect_err("refused");
            assert!(
                !err.0.contains("no server running"),
                "validation must refuse before dialing: {}",
                err.0
            );
        }
    }

    /// Arguments outside a request struct's schema are refused before
    /// dialing, by a message that names the argument.
    #[tokio::test]
    async fn typed_arguments_are_refused_naming_the_argument() {
        for (tool, mut args, named) in [
            (
                "phux_spawn",
                json!({ "retain_secs": 86_401 }),
                "`retain_secs`",
            ),
            ("phux_spawn", json!({ "cwd": null }), "`cwd`"),
            ("phux_spawn", json!({ "command": [""] }), "`command`"),
            (
                "phux_signal",
                json!({ "target": "@1", "signal": "hup" }),
                "`signal`",
            ),
            (
                "phux_tag",
                json!({ "action": "ls", "target": "@1", "x": 1 }),
                "`x`",
            ),
            ("phux_rename", json!({ "session": "a" }), "`new_name`"),
            (
                "phux_move_pane",
                json!({ "source": "@1", "target": "@2", "direction": "up" }),
                "`direction`",
            ),
            (
                "phux_swap_pane",
                json!({ "first": "@1", "second": 2 }),
                "`second`",
            ),
        ] {
            args["socket"] = json!("/nonexistent/phux-mcp-pane-tools.sock");
            let result = crate::tools::call_registered(tool, &args).await;
            assert!(
                matches!(&result, Err(err) if err.0.contains(named) && !err.0.contains("no server")),
                "{tool} {args}: {result:?}"
            );
        }
    }

    /// connection.
    #[tokio::test]
    async fn an_all_zero_idempotency_key_is_a_contract_refusal() {
        let err = spawn(&json!({
            "idempotency_key": "00000000000000000000000000000000",
            "socket": "/nonexistent/phux.sock",
        }))
        .await
        .unwrap_err();
        let document: Value = serde_json::from_str(&err.0).expect("a JSON error line");
        assert_eq!(document["error"]["code"], "invalid_idempotency_key");
        assert_eq!(document["exit_code"], 2);
    }

    #[tokio::test]
    async fn timed_retention_refuses_a_placed_spawn_before_connecting() {
        let args = json!({ "target": "@1", "retain_secs": 0, "socket": "/nonexistent/phux.sock" });
        let error = spawn(&args).await.unwrap_err();
        let document: Value = serde_json::from_str(&error.0).unwrap();
        assert_eq!(document["error"]["code"], "usage_error");
        let message = document["error"]["message"].as_str().unwrap();
        assert!(message.contains("timed screen retention"), "{message}");
    }

    #[test]
    fn cli_ratio_reads_the_argument_as_the_cli_parsed_it() {
        assert!((cli_ratio(None).unwrap() - 0.5).abs() < f32::EPSILON);
        assert_eq!(
            cli_ratio(Some(0.3)).unwrap().to_bits(),
            "0.3".parse::<f32>().unwrap().to_bits()
        );
        let spawn = |ratio| Spawn::parse(&json!({ "target": "@1", "ratio": ratio }));
        assert!(spawn(json!(1.0)).is_err());
    }
}
