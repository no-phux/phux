//! Complete registration evidence from the actual native consumers.
use crate::desk::Desk;
use phux_plugin::catalog::{
    CatalogEntry, CatalogSnapshot, Contribution, ContributionId, ContributionKind,
};
use phux_plugin::health::{ContributionOverride, ContributionState, ContributionSupport};
use std::collections::BTreeSet;

pub(super) const KINDS: &[ContributionKind] = &[
    ContributionKind::Action,
    ContributionKind::Pane,
    ContributionKind::Profile,
    ContributionKind::Link,
    ContributionKind::Sidebar,
    ContributionKind::Widget,
];

pub(super) fn observe(
    desk: &Desk,
    catalog: &CatalogSnapshot,
) -> (BTreeSet<ContributionId>, Vec<ContributionOverride>) {
    let sections = sections(desk, catalog);
    let mut active = BTreeSet::new();
    let mut exceptions = Vec::new();
    for entry in &catalog.entries {
        if let Some(reason) = unsupported(desk, entry) {
            exceptions.push(exception(
                entry,
                ContributionSupport::Unsupported,
                Some(ContributionState::Inactive),
                reason,
            ));
            continue;
        }
        if registered(desk, entry, &sections) {
            active.insert(entry.id.clone());
        } else if matches!(&entry.contribution, Contribution::Sidebar(_)) {
            exceptions.push(exception(entry, ContributionSupport::Supported, Some(ContributionState::Inactive), format!("No matching installed sidebar section in declaration order; native strip capacity is {} sections.", phux_plugin::sidebar::MAX_SECTIONS)));
        }
        if let Some(fact) = contextual_exception(desk, entry) {
            exceptions.push(fact);
        }
    }
    (active, exceptions)
}

fn unsupported(desk: &Desk, entry: &CatalogEntry) -> Option<String> {
    if desk.native.is_some() || desk.phone.is_some() {
        return Some(
            "Portable native extensions are not registered in the embedded/phone presentation."
                .into(),
        );
    }
    match &entry.contribution {
        Contribution::Theme(_) => Some("Rune does not adapt external plugin theme directories; built-in/Ghostty/Omarchy themes are separate.".into()),
        Contribution::Agent(_) => Some("Rune observes ordinary agent facets but does not register manifest agent launchers; server activation has a separate owner.".into()),
        Contribution::Widget(widget) if !matches!(widget.kind.as_str(), "exec" | "text") => Some(format!("Rune registers exec/text widgets, not terminal-status widget kind {:?}.", widget.kind)),
        Contribution::Pane(_) | Contribution::Profile(_) => desk.extension_launch_issue(&entry.id),
        _ => None,
    }
}

fn registered(desk: &Desk, entry: &CatalogEntry, sections: &BTreeSet<ContributionId>) -> bool {
    match &entry.contribution {
        Contribution::Action(action) => desk.plugins.actions.catalog.iter().any(|a| {
            a.plugin == entry.id.plugin && a.id == entry.id.local && a.title == action.title
        }),
        Contribution::Link(handler) => desk.plugins.actions.links.iter().any(|link| {
            link.plugin == entry.id.plugin
                && link.plugin_root == entry.plugin_root
                && link.handler == *handler
        }),
        Contribution::Sidebar(_) => sections.contains(&entry.id),
        Contribution::Widget(_) => desk
            .plugins
            .surfaces
            .widgets
            .iter()
            .any(|w| w.plugin == entry.id.plugin && w.id == entry.id.local),
        // These are lazy launch registrations in the real generation-qualified
        // palette/typed planner, not proof a pane execution has been started.
        Contribution::Pane(_) | Contribution::Profile(_) => true,
        Contribution::Theme(_) | Contribution::Agent(_) => false,
    }
}

fn sections(desk: &Desk, catalog: &CatalogSnapshot) -> BTreeSet<ContributionId> {
    catalog
        .entries
        .iter()
        .filter_map(|entry| {
            let Contribution::Sidebar(section) = &entry.contribution else {
                return None;
            };
            Some((entry, section))
        })
        .zip(&desk.plugins.surfaces.sections)
        .filter(|((_, declaration), actual)| {
            declaration.title == actual.title
                && declaration.format == actual.format
                && declaration.rows == actual.rows
        })
        .map(|((entry, _), _)| entry.id.clone())
        .collect()
}

fn contextual_exception(desk: &Desk, entry: &CatalogEntry) -> Option<ContributionOverride> {
    match &entry.contribution {
        Contribution::Pane(_) | Contribution::Profile(_) if !desk.extension_local_package_available() => Some(exception(entry, ContributionSupport::Partial, None, "Native launch is registered, but package files may only launch through a captured local UDS target, never a remote/satellite filesystem.".into())),
        Contribution::Widget(widget) if widget.kind == "exec" => desk.plugins.surfaces.runner_error.as_ref().map(|reason| exception(entry, ContributionSupport::Supported, Some(ContributionState::Failed), format!("Native widget worker failed to start: {reason}"))),
        _ => None,
    }
}

fn exception(
    entry: &CatalogEntry,
    support: ContributionSupport,
    state: Option<ContributionState>,
    reason: String,
) -> ContributionOverride {
    ContributionOverride {
        id: entry.id.clone(),
        support,
        state,
        reason,
    }
}
