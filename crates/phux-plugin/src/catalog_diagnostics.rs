use phux_config::plugin::{PluginManifest, PluginPlatform, platforms_allow};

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
