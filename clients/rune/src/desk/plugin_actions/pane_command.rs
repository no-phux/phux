//! Resolve only the admitted manifest template. Invocation-specific data is
//! injected into that invocation's pane, never into a shared/latest state file.
use super::Dialogue;
use crate::desk::Desk;
use phux_client_runtime::control::SpawnRequest;
use phux_config::plugin::PluginPanePlacement;
use phux_plugin::ActionTarget;
use phux_plugin::catalog::{Contribution, ContributionId, ContributionKind};
use phux_protocol::ids::ResourceId;

impl Desk {
    pub(super) fn plugin_pane_command(
        &self,
        d: &Dialogue,
        pane: &str,
    ) -> Result<(String, SpawnRequest), String> {
        local_package_route(&d.scope.resource, &d.scope.target)?;
        let (title, _, mut request) = self.declared_pane(&d.scope.plugin, pane)?;
        let env = request.env.get_or_insert_default();
        env.push((
            "PHUX_ACTION_CONTEXT".into(),
            serde_json::to_string(&d.scope.context).map_err(|e| e.to_string())?,
        ));
        inject_courier(d, env)?;
        request.session_id = d.scope.target.session_handle;
        Ok((title, request))
    }

    /// A `[[panes]]` declaration from the admitted catalog as a spawn: its
    /// argv, the package root as cwd and the plugin's own variables. No
    /// invocation data; callers add their own and pick the session.
    pub(in crate::desk) fn declared_pane(
        &self,
        plugin: &str,
        pane: &str,
    ) -> Result<(String, PluginPanePlacement, SpawnRequest), String> {
        let id = ContributionId::new(ContributionKind::Pane, plugin, pane);
        let entry = self
            .plugins
            .actions
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.entries.iter().find(|entry| entry.id == id))
            .ok_or("Pane is not declared by this plugin in the admitted catalog.")?;
        let Contribution::Pane(pane) = &entry.contribution else {
            return Err("Contribution is not a pane declaration.".into());
        };
        let root = entry
            .plugin_root
            .to_str()
            .ok_or("Package root is not representable as UTF-8 on the server wire.")?;
        let state = phux_plugin::paths::default_plugin_state_dir(plugin);
        let state = state
            .to_str()
            .ok_or("Plugin state path is not representable as UTF-8 on the server wire.")?;
        let env = vec![
            ("PHUX_PLUGIN_ID".into(), plugin.to_owned()),
            ("PHUX_PLUGIN_PANE_ID".into(), pane.id.clone()),
            ("PHUX_PLUGIN_ROOT".into(), root.to_owned()),
            ("PHUX_PLUGIN_STATE".into(), state.to_owned()),
        ];
        Ok((
            pane.title.clone(),
            pane.placement,
            SpawnRequest {
                command: Some(pane.command.clone()),
                cwd: Some(root.to_owned()),
                env: Some(env),
                session_id: None,
                initial_size: self.tab_spawn_size(),
            },
        ))
    }
}

/// Packages live on this machine: their argv and root only mean something to
/// a server on the same filesystem.
pub(in crate::desk) fn local_package_route(
    resource: &ResourceId,
    target: &ActionTarget,
) -> Result<(), String> {
    if resource.host().is_some() {
        return Err("Declared pane launch on satellite anchors is unavailable.".into());
    }
    if target.transport.as_deref() != Some("uds") || target.route.as_deref() != Some("local") {
        return Err("Declared pane packages are client-local; this remote primary server has no attested same filesystem/package root.".into());
    }
    Ok(())
}

fn inject_courier(d: &Dialogue, env: &mut Vec<(String, String)>) -> Result<(), String> {
    let Some(session) = d.session.as_ref() else {
        return Ok(());
    };
    if session.is_retired() {
        return Err("Invocation retired before declared pane launch.".into());
    }
    let path = session
        .invocation_path()
        .to_str()
        .ok_or("Invocation courier path cannot be represented exactly as UTF-8.")?;
    env.push(("PHUX_PLUGIN_INVOCATION".into(), path.to_owned()));
    Ok(())
}
