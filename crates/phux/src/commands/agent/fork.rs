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
    

    

}
