//! Searchable facts from the effective shared catalog and this adapter's actual
//! presentation capabilities. These are not a second activation/health authority.
use crate::attach::{Dial, plugin_panes::PluginPaneEntry};
use crate::render::overlay::SelectItem;
use phux_plugin::catalog::{CatalogEntry, CatalogSnapshot, Contribution};

pub(in crate::attach) const DIAGNOSTICS: &str = "catalog-diagnostics";
pub(in crate::attach) fn diagnostic_action() -> phux_config::keybind::ResolvedAction {
    crate::attach::resolved(
        "plugin-action",
        std::collections::BTreeMap::from([(DIAGNOSTICS.into(), toml::Value::Boolean(true))]),
    )
}

pub(in crate::attach) fn show_diagnostics(
    ctx: &mut crate::attach::input_dispatch::DispatchCtx<'_>,
) {
    let items = diagnostic_items(ctx.plugin_catalog, ctx.plugin_panes, ctx.control_dial);
    ctx.overlays.push(Box::new(
        crate::render::overlay::SelectList::new(
            "Extensions: catalog and capabilities",
            items,
            ctx.theme,
        )
        .with_placeholder("Search facts; Enter copies a diagnostic"),
    ));
}

pub(in crate::attach) fn diagnostic_items(
    catalog: &CatalogSnapshot,
    panes: &[PluginPaneEntry],
    dial: Option<&Dial>,
) -> Vec<SelectItem> {
    let mut lines = vec![format!("TUI catalog generation {}: installed in this attach; not a server health claim", catalog.generation),
        "Server activation: unknown — shared activation observer export is not linked in this producer build".into()];
    for row in &catalog.rows {
        lines.push(format!(
            "{}: {:?}; enabled={}",
            row.plugin_id.as_deref().unwrap_or("unidentified manifest"),
            row.status,
            row.enabled
        ));
        lines.extend(row.diagnostics.iter().cloned());
    }
    lines.extend(
        catalog
            .entries
            .iter()
            .map(|entry| contribution_fact(entry, panes, dial)),
    );
    for manifest in &catalog.manifests {
        if manifest.ui.is_some() {
            lines.push(format!(
                "{} [ui]: unsupported — Rune confined UI scripts have no TUI presentation adapter",
                manifest.id
            ));
        }
    }
    lines.into_iter().map(fact_item).collect()
}

fn contribution_fact(
    entry: &CatalogEntry,
    panes: &[PluginPaneEntry],
    dial: Option<&Dial>,
) -> String {
    let identity = format!(
        "{} / {:?} / {}",
        entry.id.plugin, entry.id.kind, entry.id.local
    );
    let support = match &entry.contribution {
        Contribution::Action(_) => "native key/palette action".into(),
        Contribution::Pane(_) => pane_support(dial).into(),
        Contribution::Profile(profile) => profile_support(profile, &entry.id.plugin, panes),
        Contribution::Link(_) => "unsupported — terminal link UI copies links or opens approved OS URLs, not manifest handlers".into(),
        Contribution::Sidebar(_) => "native sidebar section over captured session pane facts".into(),
        Contribution::Widget(_) => "native status widget registry".into(),
        Contribution::Theme(_) => "native terminal color theme".into(),
        Contribution::Agent(agent) => format!("declaration {:?}, attention {:?}; execution health is not inferred from declared state", agent.state, agent.attention),
    };
    format!("{identity}: {support}")
}
fn pane_support(dial: Option<&Dial>) -> &'static str {
    match dial {
        Some(Dial::Uds(_)) => "native split/tab/zoomed/overlay template",
        _ => "unsupported on remote primary — no executable mapping for the local plugin package",
    }
}
fn profile_support(
    profile: &phux_config::plugin::PluginManifestProfile,
    plugin: &str,
    panes: &[PluginPaneEntry],
) -> String {
    if profile.panes.is_empty() {
        return "unsupported — profile has no pane roles; terminal client does not supervise profile hooks or agents".into();
    }
    if profile.panes.len() > 16 {
        return "unsupported — native profile composition is bounded to 16 pane roles".into();
    }
    if !profile.panes.iter().all(|role| {
        panes
            .iter()
            .any(|pane| pane.plugin_id == plugin && pane.pane_id == role.pane)
    }) {
        return "unavailable — a declared pane role has no hostable catalog template".into();
    }
    "native manifest pane composition; hook supervision stays with the server".into()
}
fn fact_item(fact: String) -> SelectItem {
    let text = crate::attach::plugin_session::dialog::display_text(&fact, 2048);
    let action = crate::attach::resolved(
        "copy-text",
        std::collections::BTreeMap::from([("text".into(), toml::Value::String(text.clone()))]),
    );
    SelectItem::new(text, action)
}
