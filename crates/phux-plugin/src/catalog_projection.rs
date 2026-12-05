use crate::catalog::{CatalogRow, ContributionId, ContributionKind};
use phux_config::plugin::{PluginManifest, PluginManifestProfile, PluginPlatform, platforms_allow};
use std::collections::BTreeSet;

pub(super) fn project_platforms(manifest: &mut PluginManifest, row: &mut CatalogRow) {
    let plugin = manifest.id.clone();
    let mut admit = |kind, id: &str, platforms: Option<&[PluginPlatform]>| {
        if platforms_allow(platforms) {
            return true;
        }
        row.unavailable_contributions
            .push(ContributionId::new(kind, &plugin, id));
        row.diagnostics
            .push(format!("{kind:?} {id:?} excludes current platform"));
        false
    };
    manifest.actions.retain(|item| {
        admit(
            ContributionKind::Action,
            &item.id,
            item.platforms.as_deref(),
        )
    });
    manifest
        .panes
        .retain(|item| admit(ContributionKind::Pane, &item.id, item.platforms.as_deref()));
    manifest
        .links
        .retain(|item| admit(ContributionKind::Link, &item.id, item.platforms.as_deref()));
    // Event dependencies are part of composition too, although hooks are not
    // frontend catalog contributions.
    manifest
        .events
        .retain(|item| platforms_allow(item.platforms.as_deref()));
    project_profiles(manifest, row);
}

struct ProfileScope<'a> {
    actions: BTreeSet<&'a str>,
    panes: BTreeSet<&'a str>,
    events: BTreeSet<&'a str>,
}

fn project_profiles(manifest: &mut PluginManifest, row: &mut CatalogRow) {
    let scope = ProfileScope {
        actions: manifest
            .actions
            .iter()
            .map(|item| item.id.as_str())
            .collect(),
        panes: manifest.panes.iter().map(|item| item.id.as_str()).collect(),
        events: manifest
            .events
            .iter()
            .map(|item| item.id.as_str())
            .collect(),
    };
    manifest.profiles.retain(|profile| {
        let missing = missing_dependencies(profile, &scope);
        if missing.is_empty() {
            return true;
        }
        row.unavailable_contributions.push(ContributionId::new(
            ContributionKind::Profile,
            &manifest.id,
            &profile.id,
        ));
        row.diagnostics.push(format!(
            "profile {:?} unavailable: excluded dependencies {}",
            profile.id,
            missing.join(", ")
        ));
        false
    });
}

fn missing_dependencies(profile: &PluginManifestProfile, scope: &ProfileScope<'_>) -> Vec<String> {
    let mut missing = Vec::new();
    for action in &profile.actions {
        if !scope.actions.contains(action.as_str()) {
            missing.push(format!("action {action:?}"));
        }
    }
    for event in &profile.events {
        if !scope.events.contains(event.as_str()) {
            missing.push(format!("event {event:?}"));
        }
    }
    for role in &profile.panes {
        if !scope.panes.contains(role.pane.as_str()) {
            missing.push(format!("pane {:?}", role.pane));
        }
    }
    missing
}
