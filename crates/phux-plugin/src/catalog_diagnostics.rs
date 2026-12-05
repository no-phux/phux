use phux_config::plugin::{PluginManifest, PluginPlatform, platforms_allow};

pub(super) fn validate_contributions(
    manifest: &mut PluginManifest,
    row: &mut crate::catalog::CatalogRow,
) {
    manifest.widgets.retain(|widget| {
        let spec = phux_config::WidgetSpec {
            kind: widget.kind.clone(),
            opts: widget.opts.clone(),
        };
        if let Err(error) = phux_config::widget::validate(&spec) {
            row.invalid_contributions
                .push(format!("widget {}", widget.id));
            row.diagnostics
                .push(format!("invalid widget {:?}: {error}", widget.id));
            return false;
        }
        true
    });
    manifest.themes.retain(|theme| {
        if let Err(error) = phux_config::theme::load_dir(&theme.path) {
            row.invalid_contributions
                .push(format!("theme {}", theme.name));
            row.diagnostics
                .push(format!("invalid theme {:?}: {error}", theme.name));
            return false;
        }
        true
    });
}

pub(super) fn report_entry_platforms(manifest: &PluginManifest, diagnostics: &mut Vec<String>) {
    let mut report = |kind, id: &str, platforms: Option<&[PluginPlatform]>| {
        if !platforms_allow(platforms) {
            diagnostics.push(format!("{kind} {id:?} excludes current platform"));
        }
    };
    for action in &manifest.actions {
        report("action", &action.id, action.platforms.as_deref());
    }
    for pane in &manifest.panes {
        report("pane", &pane.id, pane.platforms.as_deref());
    }
    for link in &manifest.links {
        report("link", &link.id, link.platforms.as_deref());
    }
}
