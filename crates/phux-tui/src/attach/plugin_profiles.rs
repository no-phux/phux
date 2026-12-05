//! Profiles compose declared portable pane templates through the ordinary
//! pane dispatcher. Disabled/unsupported roles never become dead palette rows.
use super::plugin_panes::PluginPaneEntry;
use crate::render::overlay::SelectItem;
use phux_plugin::catalog::{CatalogSnapshot, Contribution};

pub(in crate::attach) struct Open {
    pub generation: u64,
    pub anchor: phux_protocol::ResourceId,
    pub action: phux_config::keybind::ResolvedAction,
}

pub(in crate::attach) fn rows(
    catalog: &CatalogSnapshot,
    panes: &[PluginPaneEntry],
) -> Vec<SelectItem> {
    let registered = registered_ids(catalog, panes);
    catalog
        .entries
        .iter()
        .filter(|entry| registered.contains(&entry.id))
        .filter_map(|entry| {
            let Contribution::Profile(profile) = &entry.contribution else {
                return None;
            };
            let args = std::collections::BTreeMap::from([
                (
                    "plugin".into(),
                    toml::Value::String(entry.id.plugin.clone()),
                ),
                ("profile".into(), toml::Value::String(profile.id.clone())),
            ]);
            Some(SelectItem::new(
                format!("plugin profile: {}: {}", entry.id.plugin, profile.title),
                crate::attach::resolved("plugin-pane", args),
            ))
        })
        .collect()
}

/// The exact native profile launch registrations used by the palette builder.
pub(crate) fn registered_ids(
    catalog: &CatalogSnapshot,
    panes: &[PluginPaneEntry],
) -> std::collections::BTreeSet<phux_plugin::catalog::ContributionId> {
    catalog
        .entries
        .iter()
        .filter_map(|entry| {
            let Contribution::Profile(profile) = &entry.contribution else {
                return None;
            };
            hostable(profile, &entry.id.plugin, panes).then(|| entry.id.clone())
        })
        .collect()
}

pub(in crate::attach) fn queue(
    ctx: &mut super::input_dispatch::DispatchCtx<'_>,
    plugin: &str,
    id: &str,
    anchor: &phux_protocol::ResourceId,
) -> bool {
    let Some(profile) = ctx.plugin_catalog.entries.iter().find_map(|entry| {
        if entry.id.plugin != plugin || entry.id.local != id {
            return None;
        }
        if let Contribution::Profile(profile) = &entry.contribution {
            Some(profile)
        } else {
            None
        }
    }) else {
        return false;
    };
    if !hostable(profile, plugin, ctx.plugin_panes) {
        return false;
    }
    if ctx.plugin_sessions.profiles.len() + profile.panes.len() > 32 {
        return false;
    }
    ctx.plugin_sessions
        .profiles
        .extend(profile.panes.iter().filter_map(|role| {
            let pane = ctx
                .plugin_panes
                .iter()
                .find(|pane| pane.plugin_id == plugin && pane.pane_id == role.pane)?;
            Some(Open {
                generation: ctx.plugin_catalog.generation,
                anchor: anchor.clone(),
                action: pane.resolved_action(),
            })
        }));
    true
}

fn hostable(
    profile: &phux_config::plugin::PluginManifestProfile,
    plugin: &str,
    panes: &[PluginPaneEntry],
) -> bool {
    !profile.panes.is_empty()
        && profile.panes.len() <= 16
        && profile.panes.iter().all(|role| {
            panes
                .iter()
                .any(|pane| pane.plugin_id == plugin && pane.pane_id == role.pane)
        })
}
