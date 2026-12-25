//! `phux plugin list` for a person: one line for each plugin, and below it
//! only what is wrong with it. `plugin inspect` and `--json` say the rest.

use std::fmt::Write as _;

use phux_config::plugin::PluginManifest;
use phux_plugin::catalog::{CatalogRow, CatalogStatus};
use phux_plugin::health::PluginHealth;

/// The line and its problems. `row` and `manifest` are what the config names.
pub(super) fn lines(
    plugin: &PluginHealth,
    row: Option<&CatalogRow>,
    manifest: Option<&PluginManifest>,
) -> Vec<String> {
    let path = plugin.manifest_path.display();
    let id = plugin.plugin_id.as_deref();
    let mut line = id.map_or_else(|| path.to_string(), str::to_owned);
    if let Some(version) = &plugin.version.value {
        let _ = write!(line, " {version}");
    }
    if let Some(name) = manifest.map(|manifest| manifest.name.as_str()) {
        let _ = write!(line, "  {name}");
    }
    let _ = write!(line, "  ({})", state(plugin));
    let mut lines = vec![line];
    if let Some(row) = row {
        lines.extend(row.diagnostics.iter().map(|why| format!("  {why}")));
    }
    for runtime in &plugin.runtime {
        let retry = runtime
            .observed
            .as_ref()
            .and_then(|seen| seen.retry_after_ms);
        if let (Some(wait), Some(id)) = (retry, id) {
            lines.push(format!(
                "  its {} command `{}` keeps ending; the next try is in {} s (`phux plugin log {id}`)",
                runtime.kind,
                runtime.entry_id,
                wait.div_ceil(1000)
            ));
        }
    }
    lines
}

const fn state(plugin: &PluginHealth) -> &'static str {
    match plugin.catalog_status {
        CatalogStatus::Ready if plugin.enabled => "on",
        CatalogStatus::Ready | CatalogStatus::Disabled => "off",
        CatalogStatus::Invalid => "cannot be read",
        CatalogStatus::Unsupported => "not for this system",
        CatalogStatus::Conflict => "another plugin has the same id",
    }
}
