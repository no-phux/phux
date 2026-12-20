use std::collections::{BTreeMap, BTreeSet};

pub(crate) use phux_client::archive::{
    FailedRestore, RestoreSummary, RestoreWarning, WorkspaceAgentSession, WorkspaceArchive,
    WorkspaceLayoutNode, WorkspacePane, WorkspaceSession, WorkspaceSplitDir, WorkspaceWindow,
};

pub(crate) const ARCHIVE_SCHEMA_VERSION: u8 = 3;
const LEGACY_ARCHIVE_SCHEMA_VERSION: u8 = 1;
const AGENT_SESSION_ARCHIVE_SCHEMA_VERSION: u8 = 2;
pub(crate) const RESTORE_SUMMARY_SCHEMA_VERSION: u8 = 2;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RestorePlan {
    pub(crate) creates: Vec<CreateRequest>,
    pub(crate) skipped_existing: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CreateRequest {
    pub(crate) name: String,
    pub(crate) cwd: Option<String>,
    /// Session identity for organization records and legacy tags. Unlike
    /// `cwd`, this never overrides an archived pane's launch directory.
    pub(crate) directory: Option<String>,
    pub(crate) host: Option<String>,
    pub(crate) project: Option<String>,
    /// Recreated as the session's `project.link` attribute.
    pub(crate) project_link: Option<String>,
    pub(crate) command: Option<Vec<String>>,
    pub(crate) agent_session: Option<WorkspaceAgentSession>,
    pub(crate) native_launch: Option<phux_protocol::native_agent::SpawnNativeAgent>,
    /// The seed pane's extra environment (see [`WorkspacePane::env`]).
    pub(crate) env: BTreeMap<String, String>,
    /// `(window index, pane index)` into [`Self::windows`] of the pane whose
    /// `cwd`/`command`/`agent_session` seeded the fields above — the one
    /// pane the session-create call itself produces. `None` when the
    /// session has no panes at all.
    pub(crate) seed_position: Option<(usize, usize)>,
    /// The full archived window/pane structure: every other
    /// pane here is spawned and placed to replay the captured split tree
    /// after the seed pane exists. Empty for a schema-1 archive or a
    /// session with no windows.
    pub(crate) windows: Vec<WorkspaceWindow>,
}

pub(crate) fn parse_archive(input: &str) -> Result<WorkspaceArchive, String> {
    let archive: WorkspaceArchive = serde_json::from_str(input)
        .map_err(|err| format!("invalid workspace archive JSON: {err}"))?;
    if !matches!(
        archive.schema_version,
        LEGACY_ARCHIVE_SCHEMA_VERSION
            | AGENT_SESSION_ARCHIVE_SCHEMA_VERSION
            | ARCHIVE_SCHEMA_VERSION
    ) {
        return Err(format!(
            "unsupported workspace archive schema {}; expected 1, 2 or {ARCHIVE_SCHEMA_VERSION}",
            archive.schema_version
        ));
    }
    validate_archive(&archive)?;
    Ok(archive)
}

pub(crate) fn restore_plan(
    archive: &WorkspaceArchive,
    existing_sessions: &[String],
) -> Result<RestorePlan, String> {
    validate_archive(archive)?;
    let existing: BTreeSet<&str> = existing_sessions.iter().map(String::as_str).collect();
    let mut creates = Vec::new();
    let mut skipped_existing = Vec::new();
    for session in &archive.sessions {
        if existing.contains(session.name.as_str()) {
            skipped_existing.push(session.name.clone());
            continue;
        }
        let seed_position = preferred_pane_position(session);
        let pane = seed_position.map(|(wi, pi)| &session.windows[wi].panes[pi]);
        creates.push(CreateRequest {
            name: session.name.clone(),
            host: session.host.clone(),
            project: session.project.clone(),
            project_link: session.project_link.clone(),
            directory: session
                .cwd
                .clone()
                .or_else(|| pane.and_then(|pane| pane.cwd.clone())),
            cwd: pane
                .and_then(|pane| pane.cwd.clone())
                .or_else(|| session.cwd.clone()),
            command: session
                .command
                .clone()
                .or_else(|| pane.and_then(|pane| pane.command.clone())),
            agent_session: pane.and_then(|pane| pane.agent_session.clone()),
            native_launch: pane.and_then(|pane| pane.native_launch.clone()),
            env: pane.map_or_default(|pane| pane.env.clone()),
            seed_position,
            windows: session.windows.clone(),
        });
    }
    Ok(RestorePlan {
        creates,
        skipped_existing,
    })
}

/// Rows for `archive import --plan`. The directory is the session
/// directory when the archive has one, otherwise the focused pane's cwd:
/// the active window's active pane, the same pane [`restore_plan`] would seed.
pub(crate) fn organization_rows(
    archive: &WorkspaceArchive,
) -> Result<Vec<phux_client_core::organization::OrganizedSession>, String> {
    let plan = restore_plan(archive, &[])?;
    Ok(plan
        .creates
        .into_iter()
        .map(|create| phux_client_core::organization::OrganizedSession {
            name: create.name,
            host: create.host,
            directory: create.directory,
            project: create.project,
        })
        .collect())
}

fn validate_archive(archive: &WorkspaceArchive) -> Result<(), String> {
    let mut names = BTreeSet::new();
    if archive.schema_version == LEGACY_ARCHIVE_SCHEMA_VERSION
        && archive.sessions.iter().any(|session| {
            session
                .windows
                .iter()
                .flat_map(|window| &window.panes)
                .any(|pane| pane.agent_session.is_some())
        })
    {
        return Err(
            "workspace archive schema 1 cannot contain native agent session records".to_owned(),
        );
    }
    for session in &archive.sessions {
        if session.name.trim().is_empty() {
            return Err("workspace archive contains a session with an empty name".to_owned());
        }
        if !names.insert(&session.name) {
            return Err(format!(
                "workspace archive contains duplicate session '{}'",
                session.name
            ));
        }
        for pane in session.windows.iter().flat_map(|window| &window.panes) {
            if let Some(native) = &pane.native_launch {
                if archive.schema_version != ARCHIVE_SCHEMA_VERSION {
                    return Err("native SDK recipes require workspace archive schema 3".to_owned());
                }
                if pane.command.is_some() || pane.agent_session.is_some() {
                    return Err("a native SDK pane cannot also declare a terminal command or TUI agent session".to_owned());
                }
                if native.guardian.is_some()
                    || native.guardian_key.is_some()
                    || native.guardian_expected.is_some()
                {
                    return Err("archived native SDK recipes cannot carry source resource bindings or host runtime paths".to_owned());
                }
            }
            if let Some(agent) = &pane.agent_session {
                phux_client::agent_session_record::AgentSessionRecord::new(
                    &agent.plugin_id,
                    &agent.integration_id,
                    &agent.native_id,
                )
                .map_err(|err| {
                    format!(
                        "workspace archive session '{}' has an invalid agent session record: {err}",
                        session.name
                    )
                })?;
            }
        }
    }
    Ok(())
}

/// `(window index, pane index)` of the pane that seeds a session-create
/// call: the active window's active pane, else its first pane, else any
/// window's active pane, else the very first pane in the session. `None`
/// when the session has no panes at all.
fn preferred_pane_position(session: &WorkspaceSession) -> Option<(usize, usize)> {
    session
        .windows
        .iter()
        .enumerate()
        .find(|(_, window)| window.active)
        .and_then(|(window_index, window)| {
            window
                .panes
                .iter()
                .position(|pane| pane.active)
                .or(if window.panes.is_empty() {
                    None
                } else {
                    Some(0)
                })
                .map(|pane_index| (window_index, pane_index))
        })
        .or_else(|| {
            session.windows.iter().enumerate().find_map(|(wi, window)| {
                window
                    .panes
                    .iter()
                    .position(|pane| pane.active)
                    .map(|pi| (wi, pi))
            })
        })
        .or_else(|| first_pane_position(session))
}

fn first_pane_position(session: &WorkspaceSession) -> Option<(usize, usize)> {
    session
        .windows
        .iter()
        .enumerate()
        .find_map(|(wi, window)| (!window.panes.is_empty()).then_some((wi, 0)))
}

#[cfg(test)]
mod tests;
