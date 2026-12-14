//! `phux agent fork`: start a copy of a pane's agent conversation beside it.
//!
//! The fork runs the pane's integration with its `fork_args` and the stored
//! provider session id (the `phux.agent-session/v1` record `phux launch`
//! stamps, or the live `AgentSession` a shell-started agent opened), in the
//! pane's directory. The new pane is the original's child (`phux.parent/v1`).
//! When the integration's `fresh_args` can name the new session, phux mints
//! its id and stamps the fork's own resume record, as `phux launch` does;
//! otherwise the provider mints it, and the fork resumes after a restart
//! only if the agent reports that id itself.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::agent_session_record::{AgentSessionRecord, fetch_record_index};
use phux_client::attach::AttachError;
use phux_client::attach::connection::Connection;
use phux_client::layout::SplitDir;
use phux_client::selector::{Selector, format_terminal_id};
use phux_client::spawn::{PlacedSpawn, PlacedSpawnError};
use phux_config::integration::SessionResumeError;
use phux_config::socket::default_socket_path;
use phux_plugin::{LaunchMode, ResolvedLaunch};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::SpawnResult;

use crate::commands::archive::bridge;
use crate::commands::json_err::{self, codes};
use crate::exit_codes::EXIT_USAGE;
use crate::output::quoted;

const VERB: &str = "agent fork";

/// Fork the agent in `target` into a split beside it, or a new tab of its
/// session under `tab` or when the pane is not in the shown layout.
pub(super) fn run(target: &str, tab: bool, json: bool, socket: Option<PathBuf>) -> ExitCode {
    let socket_path = socket.clone().unwrap_or_else(default_socket_path);
    let request = Request {
        socket: socket_path,
        target: target.to_owned(),
        tab,
        json,
    };
    super::record::with_target_pane(Some(target), socket, VERB, None, json, move |conn, pane| {
        Box::pin(fork_pane(conn, pane, request))
    })
}

struct Request {
    socket: PathBuf,
    target: String,
    tab: bool,
    json: bool,
}

async fn fork_pane(
    conn: &mut Connection,
    pane: ResourceId,
    Request {
        socket,
        target,
        tab,
        json,
    }: Request,
) -> Result<ExitCode, AttachError> {
    let ResourceId::Local { id: parent } = pane else {
        let why = "only a pane on this machine can be forked".to_owned();
        return Ok(refuse(why, json));
    };
    let snapshot = phux_client::state::get_state_on(conn)
        .await?
        .into_snapshot_ignoring_degradation();
    let recorded = match fetch_record_index(&socket, &snapshot).await {
        Ok(recorded) => recorded,
        Err(err) => {
            error!("could not read agent sessions: {err}");
            return Ok(ExitCode::FAILURE);
        }
    };
    // A shell-started agent carries a live `AgentSession`, not a record.
    let (records, _) = bridge::bridge_live_agent_sessions(
        &snapshot,
        recorded,
        &HashMap::new(),
        bridge::resolve_resume_owner,
    );
    let cwd = phux_client::resource::find(&snapshot, &pane)
        .and_then(|info| info.cwd.as_deref())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"));
    let config_path = phux_config::loader::config_path();
    let planned = plan(&pane, records.get(&pane), |integration| {
        phux_plugin::resolve_launch(&config_path, integration, &[], &cwd, LaunchMode::Terminal)
            .map_err(|err| err.to_string())
    });
    let (resolved, argv, record) = match planned {
        Ok(planned) => planned,
        Err(why) => return Ok(refuse(why, json)),
    };
    let agent_session = match record.as_ref().map(AgentSessionRecord::encode).transpose() {
        Ok(record) => record,
        Err(err) => {
            error!("could not encode agent session provenance: {err}");
            return Ok(ExitCode::FAILURE);
        }
    };
    let frame = crate::commands::launch::spawn_resource_frame(
        1,
        argv.clone(),
        resolved.cwd.display().to_string(),
        None,
        agent_session,
        None,
    );
    let split = if tab {
        None
    } else {
        let placed =
            match PlacedSpawn::from_spawn_frame(frame.clone(), SplitDir::Vertical, 0.5, None) {
                Ok(spawn) => spawn
                    .run(&socket, &Selector::ResourceId(parent), 1)
                    .await
                    .map(|(result, _)| result),
                Err(err) => Err(err),
            };
        (!opens_a_tab_instead(&placed)).then_some(placed)
    };
    let placement = match (&split, tab) {
        (Some(_), _) => Placement::Split,
        (None, true) => Placement::Tab,
        (None, false) => Placement::TabFallback,
    };
    let placed = match split {
        Some(placed) => placed,
        None => match phux_client::spawn::session_name_for_terminal(&snapshot, &pane) {
            Some(session) => PlacedSpawn::run_in_session(frame, &socket, &session, 1).await,
            None => Err(PlacedSpawnError::Invalid("the pane's session is gone")),
        },
    };
    Ok(match placed {
        Ok(SpawnResult::Ok(child)) => {
            record_parent(&socket, &child, parent).await;
            print_forked(&pane, &child, placement, &resolved, &argv, json)
        }
        Ok(SpawnResult::Err(err)) => crate::commands::spawn::report_spawn_error(json, &err),
        Ok(_) => {
            error!(
                "{}",
                phux_client::explain::unexpected_reply("SPAWN_RESOURCE")
            );
            ExitCode::FAILURE
        }
        Err(err) => {
            crate::commands::spawn::report_placement_error(&err, &socket, VERB, &target, json)
        }
    })
}

/// Whether a refused split should open the fork in a new tab instead: only
/// when the pane is not in the shown layout. That refusal comes before any
/// creation is sent, so nothing has started yet.
const fn opens_a_tab_instead(split: &Result<SpawnResult, PlacedSpawnError>) -> bool {
    matches!(split, Err(PlacedSpawnError::NotPlaced))
}

/// Where the fork went.
#[derive(Clone, Copy)]
enum Placement {
    Split,
    Tab,
    /// A new tab, because the original is not in the shown layout.
    TabFallback,
}

/// The launch and argv that fork `record`'s conversation, plus the fork's
/// own resume record when phux can name its session, or why `pane` cannot
/// fork. `resolve` resolves an integration id to its current launch.
fn plan(
    pane: &ResourceId,
    record: Option<&AgentSessionRecord>,
    resolve: impl FnOnce(&str) -> Result<ResolvedLaunch, String>,
) -> Result<(ResolvedLaunch, Vec<String>, Option<AgentSessionRecord>), String> {
    let pane = format_terminal_id(pane);
    let record = record.ok_or_else(|| {
        format!(
            "pane {pane} has no agent session phux knows the id of, so there is nothing to fork"
        )
    })?;
    let resolved = resolve(&record.integration_id)?;
    if resolved.plugin_id != record.plugin_id {
        return Err(format!(
            "pane {pane}'s agent came from plugin {}, but {} now resolves to {}",
            quoted(&record.plugin_id),
            quoted(&record.integration_id),
            quoted(&resolved.plugin_id)
        ));
    }
    let argv = resolved.fork_argv(&record.native_id).map_err(|err| {
        let why = match err {
            SessionResumeError::Unsupported => "its integration declares no `fork_args`".to_owned(),
            other => other.to_string(),
        };
        format!(
            "{} cannot fork a conversation: {why}",
            resolved
                .display_name
                .as_deref()
                .unwrap_or(&resolved.integration_id)
        )
    })?;
    Ok(match super::session::prepare_for_fork(&resolved, &argv)? {
        Some(fork) => (resolved, fork.argv, Some(fork.record)),
        None => (resolved, argv, None),
    })
}

fn refuse(message: String, json: bool) -> ExitCode {
    json_err::Refusal::new(
        codes::FORK_UNSUPPORTED,
        message,
        "fork works on agents started with `phux launch` or the agent shims whose \
         integration declares `fork_args`; nothing was started",
        EXIT_USAGE,
    )
    .emit(json)
}

/// Name `parent` as the fork's `phux.parent/v1`. The pane exists either way,
/// so a failure only warns.
async fn record_parent(socket_path: &Path, child: &ResourceId, parent: u32) {
    let recorded = phux_client::spawn::record_parent(socket_path, child, parent).await;
    if !recorded.unwrap_or(false) {
        warn!("could not record @{parent} as the parent of the fork");
    }
}

fn print_forked(
    pane: &ResourceId,
    child: &ResourceId,
    placement: Placement,
    resolved: &ResolvedLaunch,
    argv: &[String],
    json: bool,
) -> ExitCode {
    let selector = format_terminal_id(child);
    if json {
        let (ResourceId::Local { id } | ResourceId::Satellite { id, .. }) = child;
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "terminal_id": id,
            "parent": format_terminal_id(pane),
            "placement": match placement {
                Placement::Split => "split",
                Placement::Tab | Placement::TabFallback => "tab",
            },
            "integration": resolved.integration_id,
            "plugin": resolved.plugin_id,
            "argv": argv,
        }));
    }
    let pane = format_terminal_id(pane);
    let place = match placement {
        Placement::Split => String::new(),
        Placement::Tab => " in a new tab".to_owned(),
        Placement::TabFallback => format!(" in a new tab ({pane} is not in the shown layout)"),
    };
    created!(
        selector,
        "Forked {pane} into pane {selector}{place}. Next: `phux agent show {selector}`."
    );
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use phux_config::integration::{
        IntegrationSessionIdentity, LaunchWorkingDirectory, SessionIdentityMode, SessionRestoreMode,
    };

    use super::*;

    fn launch(fork_args: Option<&[&str]>) -> ResolvedLaunch {
        launch_with(fork_args, None)
    }

    fn launch_with(fork_args: Option<&[&str]>, fresh_args: Option<&[&str]>) -> ResolvedLaunch {
        let args = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect();
        ResolvedLaunch {
            plugin_id: "test.fake".to_owned(),
            integration_id: "fake-agent".to_owned(),
            display_name: Some("Fake Agent".to_owned()),
            argv: vec!["fake-agent".to_owned()],
            cwd: PathBuf::from("/work"),
            working_directory: LaunchWorkingDirectory::Workspace,
            plugin_root: PathBuf::from("/plugin"),
            session_identity: Some(IntegrationSessionIdentity {
                mode: SessionIdentityMode::NativeOrPhux,
                native_env: "PHUX_FAKE_SESSION_ID".to_owned(),
                restore: SessionRestoreMode::ExternalCli,
                resume_args: Some(args(&["--resume", "${PHUX_AGENT_SESSION_ID}"])),
                fresh_args: fresh_args.map(args),
                fork_args: fork_args.map(args),
            }),
            agent_identity: None,
            native: None,
        }
    }

    fn record(plugin: &str) -> AgentSessionRecord {
        let Ok(record) = AgentSessionRecord::new(plugin, "fake-agent", "thread-7") else {
            panic!("valid record");
        };
        record
    }

    #[test]
    fn the_fork_argv_is_the_template_with_the_stored_session_id() {
        let fork = Some(&["--resume", "${PHUX_AGENT_SESSION_ID}", "--fork"][..]);
        let Ok((resolved, argv, own)) =
            plan(&ResourceId::local(3), Some(&record("test.fake")), |id| {
                assert_eq!(id, "fake-agent");
                Ok(launch(fork))
            })
        else {
            panic!("forkable");
        };
        assert_eq!(argv, ["fake-agent", "--resume", "thread-7", "--fork"]);
        assert_eq!(resolved.cwd, Path::new("/work"));
        assert!(own.is_none(), "the provider mints the fork's id");
    }

    #[test]
    fn a_fork_that_can_be_named_carries_its_own_resume_record() {
        let fork = Some(&["--fork", "${PHUX_AGENT_SESSION_ID}"][..]);
        let fresh = Some(&["--session-id", "${PHUX_AGENT_SESSION_ID}"][..]);
        let Ok((_, argv, Some(own))) =
            plan(&ResourceId::local(3), Some(&record("test.fake")), |_| {
                Ok(launch_with(fork, fresh))
            })
        else {
            panic!("a named fork");
        };
        let id = own.native_id.as_str();
        assert_ne!(id, "thread-7", "the fork's id, not the original's");
        assert!(uuid::Uuid::parse_str(id).is_ok(), "{id}");
        assert_eq!(
            argv,
            ["fake-agent", "--fork", "thread-7", "--session-id", id]
        );
        assert_eq!(own.integration_id, "fake-agent");
    }

    #[test]
    fn only_a_pane_missing_from_the_layout_falls_back_to_a_tab() {
        assert!(opens_a_tab_instead(&Err(PlacedSpawnError::NotPlaced)));
        let others = [
            Ok(SpawnResult::Ok(ResourceId::local(9))),
            Err(PlacedSpawnError::Satellite),
            Err(PlacedSpawnError::Invalid("bad")),
            Err(phux_client::org::OrgError::NotFound("target session arrangement".into()).into()),
        ];
        for split in others {
            assert!(!opens_a_tab_instead(&split), "{:?}", split.err());
        }
    }

    #[test]
    fn an_agent_that_cannot_fork_is_refused() {
        let pane = ResourceId::local(3);
        let unsupported = plan(&pane, Some(&record("test.fake")), |_| Ok(launch(None)));
        assert!(
            unsupported.is_err_and(|why| why
                == "Fake Agent cannot fork a conversation: its integration declares no `fork_args`"),
            "a template without fork_args refuses"
        );
        let unknown = plan(&pane, None, |_| {
            Ok(launch(Some(&["${PHUX_AGENT_SESSION_ID}"])))
        });
        assert!(unknown.is_err_and(|why| why.contains("pane @3 has no agent session")));
        let moved = plan(&pane, Some(&record("other.plugin")), |_| {
            Ok(launch(Some(&["${PHUX_AGENT_SESSION_ID}"])))
        });
        assert!(moved.is_err_and(|why| why.contains("now resolves to")));
    }
}
