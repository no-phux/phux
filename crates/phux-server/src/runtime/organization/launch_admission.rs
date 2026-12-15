//! Archived intent is inert until a current host template or an exact owner decision admits it.
use crate::org_wire as ow;
use crate::state::ServerState;
use phux_core::{LaunchSpec, Refusal};
use phux_protocol::ids::{OperationId, ResourceKey, Revision};

#[cfg(test)]
use raw::{INHERITED_ENV_COUNT_FIELD, INHERITED_ENV_SHA256_FIELD, launch_from_execution};
pub(in crate::runtime) use raw::{approve, prepare};

pub(super) fn relaunch_op(
    s: &ServerState,
    operation: OperationId,
    resource: ResourceKey,
    expected: Revision,
) -> Result<phux_core::Op, Refusal> {
    if let Some(receipt) = s.org().receipt(&ow::core_operation(&operation)) {
        return match &receipt.op {
            phux_core::Op::ResourceRelaunch {
                resource: target,
                expected: revision,
                ..
            } if *target == ow::core_resource_key(&resource)
                && *revision == ow::core_revision(expected) =>
            {
                Ok(receipt.op.clone())
            }
            _ => Err(Refusal::DuplicateOperation),
        };
    }
    terminal(
        s,
        &ow::core_resource_key(&resource),
        ow::core_revision(expected),
    )
    .map(|launch| phux_core::Op::ResourceRelaunch {
        resource: ow::core_resource_key(&resource),
        expected: ow::core_revision(expected),
        launch,
    })
}

/// Only current template data supplies executable argv. Archived environment
/// additions are raw executable intent and need their own owner decision.
pub(super) fn terminal(
    s: &ServerState,
    resource: &phux_core::ResourceKey,
    expected: phux_core::Revision,
) -> Result<Option<LaunchSpec>, Refusal> {
    let Some(record) = s.org().resource(resource) else {
        return Ok(None);
    };
    if record.revision != expected {
        return Ok(None);
    }
    let Some(launch) = relaunchable(record) else {
        return Ok(None);
    };
    admit(s, record, launch).map(|(spec, _)| Some(spec))
}

/// The saved Terminal recipe of a record a relaunch may start now.
fn relaunchable(record: &phux_core::Resource) -> Option<&phux_core::TerminalLaunch> {
    if record.activation.as_ref().is_some_and(|activation| {
        activation.state.is_current() || activation.state == phux_core::ExecState::Lost
    }) {
        return None;
    }
    match record.launch.as_ref() {
        Some(LaunchSpec::Terminal(launch)) => Some(launch),
        _ => None,
    }
}

/// What a relaunch of `record` starts, and the words for it; else why not.
fn admit(
    s: &ServerState,
    record: &phux_core::Resource,
    launch: &phux_core::TerminalLaunch,
) -> Result<integration::Admitted, Refusal> {
    match terminal_recipe(s, launch) {
        Ok(spec) => {
            let action = action(launch, &spec);
            Ok((spec, action))
        }
        Err(refusal) => integration::launched(s, record, launch).unwrap_or(Err(refusal)),
    }
}

/// `phux restore --dry-run`'s words for an admitted recipe.
fn action(launch: &phux_core::TerminalLaunch, spec: &LaunchSpec) -> String {
    let LaunchSpec::Terminal(admitted) = spec else {
        return "relaunch".to_owned();
    };
    if admitted.argv.is_empty() {
        return "shell".to_owned();
    }
    let provenance = launch
        .restore
        .as_deref()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(bytes).ok());
    let field = |name: &str| {
        provenance
            .as_ref()
            .and_then(|value| value.get(name))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    if let (Some(integration), Some(native_id)) = (field("integration_id"), field("native_id")) {
        return format!("resume {integration} session {native_id}");
    }
    let resumed = |record: Option<&phux_core::ProgramResume>| record.is_some_and(|r| r.tried);
    if resumed(admitted.program_resume.as_deref()) && !resumed(launch.program_resume.as_deref()) {
        return format!("resume: {}", phux_core::escape_command(&admitted.argv));
    }
    format!("run: {}", phux_core::escape_command(&admitted.argv))
}

/// The [`phux_protocol::wire::frame::RESTORE_PLAN_KEY`] document: what a
/// relaunch of each Terminal would do now, computed by the same admission a
/// relaunch runs so `phux restore --dry-run` and `phux restore` agree.
pub(in crate::runtime) fn restore_plan(s: &ServerState) -> Vec<u8> {
    let mut plan = serde_json::Map::new();
    for record in s.org().resources() {
        let Some(launch) = relaunchable(record) else {
            continue;
        };
        let entry = match admit(s, record, launch) {
            Ok((_, action)) => serde_json::json!({ "action": action }),
            Err(refusal) => serde_json::json!({ "refused": refusal.to_string() }),
        };
        plan.insert(record.key.to_string(), entry);
    }
    serde_json::to_vec(&plan).unwrap_or_else(|_| b"{}".to_vec())
}

fn terminal_recipe(
    s: &ServerState,
    launch: &phux_core::TerminalLaunch,
) -> Result<LaunchSpec, Refusal> {
    let deny = || Refusal::InvalidArgument {
        field: "archived_recipe",
        reason: "phux won't run this saved command again until you approve it".into(),
    };
    let uid = rustix::process::geteuid().as_raw();
    let mut admitted = launch.clone();
    if uid_changed(launch, uid) {
        admitted.program_resume = None;
    }
    if let Some(bytes) = &launch.restore {
        let provenance: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| deny())?;
        let integration = provenance
            .get("integration_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(deny)?;
        let plugin = provenance
            .get("plugin_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(deny)?;
        let native_id = provenance
            .get("native_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(deny)?;
        let cwd = launch.relaunch_cwd().ok_or_else(deny)?;
        let resolved = phux_plugin::resolve_launch(
            &phux_config::loader::config_path(),
            integration,
            &[],
            cwd,
            phux_plugin::LaunchMode::Terminal,
        )
        .map_err(|_| deny())?;
        if resolved.plugin_id != plugin {
            return Err(deny());
        }
        admitted.argv = resolved.resume_argv(native_id).map_err(|_| deny())?;
        admitted.cwd = Some(resolved.cwd);
        let expected_env = vec![(
            resolved
                .session_identity
                .as_ref()
                .ok_or_else(deny)?
                .native_env
                .clone(),
            native_id.to_owned(),
        )];
        if !launch.env.is_empty() && launch.env != expected_env {
            return Err(deny());
        }
        admitted.env = expected_env;
        admitted.last_cwd = None;
        admitted.resume = None;
    } else if let Some(spec) = program_resume_launch(s, &admitted, uid) {
        return Ok(spec);
    } else if let Some(resume) = admitted.resume.as_ref() {
        if !launch.env.is_empty() {
            return Err(deny());
        }
        if !resume.is_valid() {
            return Err(deny());
        }
        admitted.argv = s
            .config()
            .restore
            .resume_argv(&resume.app, &resume.token)
            .ok_or_else(deny)?;
        admitted.resume = None;
    } else {
        return shell_recipe(s, launch, admitted).ok_or_else(deny);
    }
    Ok(LaunchSpec::Terminal(admitted))
}

/// A plain shell pane: the current shell template, another listed interactive
/// shell, or a shell after a resume that was already tried. `None` is a refusal.
fn shell_recipe(
    s: &ServerState,
    launch: &phux_core::TerminalLaunch,
    mut admitted: phux_core::TerminalLaunch,
) -> Option<LaunchSpec> {
    let mut shell = phux_terminal_api::launch::default_shell_command(
        s.config().shell.as_str(),
        s.config().login_shell,
    );
    phux_terminal_api::launch::apply_term(&mut shell, s.config().term.as_str());
    let current_argv = shell.get_argv();
    let same_shell = launch.argv.is_empty()
        || (launch.argv.len() == current_argv.len()
            && launch
                .argv
                .iter()
                .zip(current_argv)
                .all(|(saved, current)| std::ffi::OsStr::new(saved) == current.as_os_str()));
    let current_env = launch
        .env
        .iter()
        .all(|(key, value)| shell.get_env(key) == Some(std::ffi::OsStr::new(value)));
    let already_tried = launch.program_resume.as_ref().is_some_and(|record| {
        record.tried
            && launch.argv == record.argv
            && launch.env.iter().all(|pair| record.env.contains(pair))
    });
    if already_tried {
        admitted.argv.clear();
        admitted.env.clear();
        return Some(LaunchSpec::Terminal(admitted));
    }
    if !same_shell
        && listed_shell(
            &launch.argv,
            &std::fs::read_to_string("/etc/shells").unwrap_or_default(),
        )
    {
        // Another interactive shell is a session, not a one-shot command:
        // keep its argv, never its saved environment.
        admitted.env.clear();
        return Some(LaunchSpec::Terminal(admitted));
    }
    if !same_shell || !current_env {
        return None;
    }
    // The current host's shell template owns these defaults. Retain the
    // semantic template, not its archived executable or injected environment.
    admitted.argv.clear();
    admitted.env.clear();
    Some(LaunchSpec::Terminal(admitted))
}

/// A trusted, allowlisted, not-yet-tried OSC 7577 record, launched as argv
/// with no shell and its recorded `[restore] program-env` variables. Anything
/// else falls through; it is not a refusal.
fn program_resume_launch(
    s: &ServerState,
    launch: &phux_core::TerminalLaunch,
    uid: u32,
) -> Option<LaunchSpec> {
    if !s.config().restore.program_resume || uid == 0 {
        return None;
    }
    let record = launch.program_resume.as_deref()?;
    if !record.is_valid() || !record.trusted || record.tried || record.uid != uid {
        return None;
    }
    if !s.config().restore.trusts_program(&record.argv) {
        return None;
    }
    let cwd = record.cwd.as_ref().filter(|dir| dir.is_dir())?;
    let mut admitted = launch.clone();
    admitted.argv.clone_from(&record.argv);
    admitted.cwd = Some(cwd.clone());
    admitted.last_cwd = None;
    // Only variables the current config still names, whatever the store says.
    let names = s.config().restore.program_env_names();
    admitted.env = record
        .env
        .iter()
        .filter(|(name, _)| names.contains(&name.as_str()))
        .cloned()
        .collect();
    admitted.resume = None;
    let mut next = record.clone();
    next.tried = true;
    admitted.program_resume = Some(Box::new(next));
    Some(LaunchSpec::Terminal(admitted))
}

/// Whether `argv` is one program listed in `shells` (the text of
/// `/etc/shells`) followed by nothing but login or interactive flags. A bare
/// name matches a listed path's file name.
fn listed_shell(argv: &[String], shells: &str) -> bool {
    let Some((program, flags)) = argv.split_first() else {
        return false;
    };
    flags
        .iter()
        .all(|flag| matches!(flag.as_str(), "-l" | "--login" | "-i"))
        && shells
            .lines()
            .map(str::trim)
            .filter(|listed| listed.starts_with('/'))
            .any(|listed| {
                listed == program
                    || (!program.contains('/')
                        && std::path::Path::new(listed).file_name()
                            == Some(std::ffi::OsStr::new(program)))
            })
}

fn uid_changed(launch: &phux_core::TerminalLaunch, uid: u32) -> bool {
    launch
        .program_resume
        .as_ref()
        .is_some_and(|record| record.uid != uid)
}

mod integration;
mod raw;

#[cfg(test)]
mod tests;
