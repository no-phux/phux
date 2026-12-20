//! Actual confined-tier ownership/permissions, not readable-package inference.
use crate::desk::Desk;
use crate::features::plugins::health::UiObservation;
use phux_plugin::health::{ContributionState, ContributionSupport, UiOverride, UiSupport};
use std::collections::BTreeSet;

pub(crate) fn observation(desk: &Desk) -> UiObservation {
    if !super::wanted(desk) {
        return UiObservation::unsupported(
            "Confined JavaScript is compiled, but [labs] plugin-ui is off or this is a phone/embedded presentation; no script registration is active in this tier.",
        );
    }
    let ui = &desk.features.plugin_ui;
    let admitted =
        super::admission::catalog_current(desk) && super::admission::source_current(desk);
    let active = ui
        .running
        .iter()
        .filter(|running| admitted && !running.held && running.stopped().is_none())
        .map(|running| running.found.id.clone())
        .collect::<BTreeSet<_>>();
    let overrides: Vec<_> = desk
        .plugins
        .actions
        .snapshot
        .iter()
        .flat_map(|s| &s.manifests)
        .filter(|manifest| manifest.ui.is_some())
        .map(|manifest| permission(desk, &manifest.id, &active))
        .collect();
    let notes = overrides
        .iter()
        .map(|fact| (fact.plugin_id.clone(), fact.reason.clone()))
        .collect();
    UiObservation {
        support: UiSupport { supported: true, reason: "This build/window enables confined JavaScript; package-specific support, permission and initialization exceptions come from this process's actual UI owner.".into() },
        active, notes, overrides,
    }
}

fn permission(desk: &Desk, plugin: &str, active: &BTreeSet<String>) -> UiOverride {
    let (support, state, reason) = permission_state(desk, plugin, active);
    UiOverride {
        plugin_id: plugin.into(),
        support,
        state: Some(state),
        reason,
    }
}

pub(super) fn permission_state(
    desk: &Desk,
    plugin: &str,
    active: &BTreeSet<String>,
) -> (ContributionSupport, ContributionState, String) {
    use ContributionState::{Active, Failed, Inactive, RestartRequired};
    use ContributionSupport::{Partial, Supported, Unsupported};
    let ui = &desk.features.plugin_ui;
    if active.contains(plugin) {
        return (
            Supported,
            Active,
            "Phux UI permission owner: granted; this process has an admitted script instance."
                .into(),
        );
    }
    if ui
        .trust
        .as_ref()
        .is_some_and(|trust| trust.declined(plugin))
    {
        return (
            Unsupported,
            Inactive,
            "Phux UI permission owner: denied; no active script instance is claimed.".into(),
        );
    }
    if ui.asking.iter().any(|ask| ask.found.id == plugin) {
        return (
            Partial,
            Inactive,
            "Phux UI permission owner: explicit approval pending; not instantiated.".into(),
        );
    }
    if let Some(running) = ui.running.iter().find(|r| r.found.id == plugin)
        && let Some(reason) = running.stopped()
    {
        return (
            Supported,
            if running.held {
                RestartRequired
            } else {
                Failed
            },
            format!("Phux UI owner: script stopped, not active: {reason}"),
        );
    }
    if let Some((_, reason)) = ui.failed.iter().find(|(found, _)| found.id == plugin) {
        return (
            Supported,
            Failed,
            format!("Phux UI owner: script validation failed, not instantiated: {reason}"),
        );
    }
    (Partial, Inactive, "Phux UI owner: no admitted instance; catalog/script/permission admission has not completed.".into())
}
