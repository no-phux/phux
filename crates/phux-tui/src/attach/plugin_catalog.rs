//! TUI projection of the shared, generation-scoped contribution catalog.
use phux_config::Config;
use phux_plugin::catalog::{CatalogSnapshot, CatalogStatus};
mod shortcuts;
pub(crate) use shortcuts::{global_unbindings, merge_shortcuts, raw_unbindings};
pub(in crate::attach) mod health;
mod presentation;
pub(in crate::attach) use presentation::show_diagnostics;
#[cfg(test)]
use shortcuts::tui_chord;

pub(crate) fn snapshot(cfg: &Config, path: &std::path::Path) -> CatalogSnapshot {
    CatalogSnapshot::from_entries(path, &cfg.plugins, 1)
}

/// Platform projection, typed identities and profile dependencies are owned by
/// the producer. All native consumers receive that same normalized generation.
pub(crate) fn manifests(catalog: &CatalogSnapshot) -> Vec<phux_config::plugin::PluginManifest> {
    catalog.manifests.clone()
}

pub(crate) fn validate(catalog: &CatalogSnapshot) -> Result<(), String> {
    if !catalog.has_errors() {
        return Ok(());
    }
    let failures: Vec<_> = catalog
        .rows
        .iter()
        .filter(|row| {
            row.enabled
                && (matches!(row.status, CatalogStatus::Invalid | CatalogStatus::Conflict)
                    || !row.invalid_contributions.is_empty())
        })
        .map(|row| {
            format!(
                "{}: {}",
                row.manifest_path.display(),
                row.diagnostics.join("; ")
            )
        })
        .collect();
    Err(failures.join("\n"))
}

#[cfg(test)]
mod tests;
