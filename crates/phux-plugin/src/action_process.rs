//! Captured declaration resolution and command/environment preparation for both
//! action transports. No adapter needs to reconstruct argv, state or authority scrubbing.
use crate::catalog::{CatalogSnapshot, CatalogStatus, ContributionId};
use crate::{CommandSpec, PluginActionError, PluginActionRequest};
use phux_config::plugin::PluginManifestAction;
use std::path::{Path, PathBuf};
use tokio::process::Command;

pub(crate) struct PreparedAction {
    pub(crate) spec: CommandSpec,
    pub(crate) state: PathBuf,
}

impl PreparedAction {
    pub(crate) fn new(
        root: &Path,
        action: &PluginManifestAction,
        request: &PluginActionRequest,
        cwd: PathBuf,
    ) -> Result<Self, PluginActionError> {
        let context = serde_json::to_string(&request.context)?;
        if context.len() > 16 * 1024 {
            return Err(PluginActionError::ContextTooLarge);
        }
        let state = crate::paths::default_plugin_state_dir(&request.plugin_id);
        crate::paths::create_state_dir(&state)?;
        Ok(Self {
            spec: CommandSpec {
                argv: crate::executable_argv(root, &action.command),
                cwd: Some(cwd),
                timeout: request.timeout,
                env: vec![
                    ("PHUX_PLUGIN_ID".into(), request.plugin_id.clone()),
                    ("PHUX_PLUGIN_ACTION_ID".into(), action.id.clone()),
                    ("PHUX_PLUGIN_ROOT".into(), root.display().to_string()),
                    ("PHUX_PLUGIN_STATE".into(), state.display().to_string()),
                    ("PHUX_ACTION_CONTEXT".into(), context),
                ],
            },
            state,
        })
    }

    pub(crate) fn command(&self, invocation: Option<&Path>) -> std::io::Result<Command> {
        let (program, args) = self.spec.argv.split_first().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "action argv is empty")
        })?;
        let mut command = Command::new(program);
        crate::prepare_action_environment(&mut command);
        command.args(args);
        if let Some(cwd) = &self.spec.cwd {
            command.current_dir(cwd);
        }
        for (key, value) in &self.spec.env {
            command.env(key, value);
        }
        if let Some(path) = invocation {
            command.env("PHUX_PLUGIN_INVOCATION", path);
        }
        Ok(command)
    }
}

pub(crate) fn resolve_catalog_action(
    catalog: &CatalogSnapshot,
    request: &PluginActionRequest,
) -> Result<(PathBuf, PluginManifestAction), PluginActionError> {
    check_availability(catalog, request)?;
    let (root, action) = catalog
        .action(&request.plugin_id, &request.action_id)
        .ok_or_else(|| PluginActionError::ActionNotFound {
            plugin_id: request.plugin_id.clone(),
            action_id: request.action_id.clone(),
        })?;
    if !captured_identity_matches(catalog, root, action, request) {
        return Err(PluginActionError::CapturedIdentityMismatch);
    }
    Ok((root.to_path_buf(), action.clone()))
}

fn captured_identity_matches(
    catalog: &CatalogSnapshot,
    root: &Path,
    action: &PluginManifestAction,
    request: &PluginActionRequest,
) -> bool {
    if action.id != request.action_id {
        return false;
    }
    catalog.manifests.iter().any(|manifest| {
        manifest.id == request.plugin_id
            && manifest.plugin_root == root
            && manifest.actions.contains(action)
    })
}

fn check_availability(
    catalog: &CatalogSnapshot,
    request: &PluginActionRequest,
) -> Result<(), PluginActionError> {
    let row = catalog
        .rows
        .iter()
        .filter(|row| row.plugin_id.as_deref() == Some(&request.plugin_id))
        .max_by_key(|row| row.enabled)
        .ok_or_else(|| PluginActionError::PluginNotFound(request.plugin_id.clone()))?;
    match row.status {
        CatalogStatus::Conflict => {
            return Err(PluginActionError::ConflictingIdentity(
                request.plugin_id.clone(),
            ));
        }
        CatalogStatus::Disabled => {
            return Err(PluginActionError::PluginDisabled(request.plugin_id.clone()));
        }
        CatalogStatus::Unsupported => return Err(PluginActionError::UnsupportedPlatform),
        CatalogStatus::Invalid => {
            return Err(PluginActionError::PluginNotFound(request.plugin_id.clone()));
        }
        CatalogStatus::Ready => {}
    }
    if row
        .unavailable_contributions
        .contains(&ContributionId::action(
            &request.plugin_id,
            &request.action_id,
        ))
    {
        return Err(PluginActionError::UnsupportedPlatform);
    }
    Ok(())
}
