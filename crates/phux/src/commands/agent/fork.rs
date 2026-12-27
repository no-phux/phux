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

use std::process::ExitCode;

use phux_client::agent_session_record::AgentSessionRecord;
use phux_client::selector::format_terminal_id;
use phux_config::integration::SessionResumeError;
use phux_plugin::ResolvedLaunch;
use phux_protocol::ids::ResourceId;

use crate::output::quoted;

/// Where the fork went.
#[derive(Clone, Copy)]
pub(crate) enum Placement {
    Split,
    Tab,
    /// A new tab, because the original is not in the shown layout.
    TabFallback,
}

/// The launch and argv that fork `record`'s conversation, plus the fork's
/// own resume record when phux can name its session, or why `pane` cannot
/// fork. `resolve` resolves an integration id to its current launch.
pub(crate) fn plan(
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

pub(crate) fn print_forked(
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
