//! Catalog-native panes/profiles are discoverable without per-plugin branches.
use crate::desk::{Desk, NoticeKind};
use crate::palette::{Item, Target};
use phux_plugin::catalog::{Contribution, ContributionId};

const PREFIX: &str = "extension-contribution/";

pub(super) fn items(desk: &Desk) -> Vec<Item> {
    let observed = desk
        .plugins
        .actions
        .snapshot
        .as_ref()
        .is_some_and(|snapshot| !snapshot.rows.is_empty())
        || !desk.plugins.actions.notes.is_empty()
        || desk.plugins.actions.rejected.is_some()
        || !desk.plugins.retiring.is_empty();
    let mut items: Vec<_> = observed
        .then(|| Item {
            title: "Extension Diagnostics".into(),
            detail: "Catalog availability and recent invocation failures".into(),
            kind: "action",
            target: Target::Feature("extension-diagnostics".into()),
        })
        .into_iter()
        .collect();
    if let Some(d) = &desk.plugins.dialogue {
        items.push(Item {
            title: "Close Active Extension".into(),
            detail: "Retire invocation-owned presentation only".into(),
            kind: "action",
            target: Target::Feature(format!("extension-close/{}", d.serial)),
        });
    }
    let Some(snapshot) = desk.plugins.actions.snapshot.as_ref() else {
        return items;
    };
    for entry in &snapshot.entries {
        let (title, kind, detail) = match &entry.contribution {
            Contribution::Pane(p) => (
                &p.title,
                "pane",
                format!("{} · {:?}", entry.id.plugin, p.placement),
            ),
            Contribution::Profile(p) => (
                &p.title,
                "profile",
                format!("{} · {} pane roles", entry.id.plugin, p.panes.len()),
            ),
            _ => continue,
        };
        // JSON tuple, not a delimiter-concatenated authority/identity token.
        let encoded = serde_json::to_string(&(snapshot.generation, &entry.id)).unwrap_or_default();
        items.push(Item {
            title: title.clone(),
            detail,
            kind,
            target: Target::Feature(format!("{PREFIX}{encoded}")),
        });
    }
    items
}

pub(super) fn run(desk: &mut Desk, id: &str) -> bool {
    if id == "extension-diagnostics" {
        desk.plugins.diagnostics_open = true;
        return true;
    }
    if let Some(serial) = id
        .strip_prefix("extension-close/")
        .and_then(|s| s.parse::<u64>().ok())
    {
        if desk
            .plugins
            .dialogue
            .as_ref()
            .is_some_and(|d| d.serial == serial)
        {
            desk.close_plugin_contribution();
        }
        return true;
    }
    let Some(encoded) = id.strip_prefix(PREFIX) else {
        return false;
    };
    let Ok((generation, contribution)) = serde_json::from_str::<(u64, ContributionId)>(encoded)
    else {
        return true;
    };
    if desk.plugins.actions.snapshot.as_ref().map(|s| s.generation) != Some(generation) {
        desk.say(
            NoticeKind::Info,
            "That extension catalog generation retired.",
        );
        return true;
    }
    desk.launch_plugin_contribution(&contribution);
    true
}
