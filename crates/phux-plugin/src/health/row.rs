//! Bind rows to captured canonical metadata, never to another row sharing an ID.
use std::path::Path;

use crate::catalog::{CatalogRow, CatalogSnapshot, CatalogStatus};
use phux_config::plugin::PluginManifest;

/// The normalizer pushes ready manifests in ready-row order. This captured
/// association survives configured symlink aliases without another filesystem read.
/// Disabled/invalid rows have no canonical metadata and must remain unknown.
pub(super) fn manifest<'a>(
    catalog: &'a CatalogSnapshot,
    row: &CatalogRow,
) -> Option<&'a PluginManifest> {
    if !row.enabled || row.status != CatalogStatus::Ready {
        return None;
    }
    let ready = |candidate: &&CatalogRow| candidate.status == CatalogStatus::Ready;
    if catalog.rows.iter().filter(ready).count() != catalog.manifests.len() {
        return None;
    }
    let position = catalog
        .rows
        .iter()
        .position(|candidate| std::ptr::eq(candidate, row))?;
    let ordinal = catalog.rows[..position].iter().filter(ready).count();
    let manifest = catalog.manifests.get(ordinal)?;
    if row.plugin_id.as_ref() != Some(&manifest.id)
        || !manifest.manifest_path.is_absolute()
        || manifest.manifest_path.parent() != Some(manifest.plugin_root.as_path())
    {
        return None;
    }
    Some(manifest)
}

/// A path in another owner's snapshot is usable only when it names one row.
pub(super) fn at_path<'a>(catalog: &'a CatalogSnapshot, path: &Path) -> Option<&'a PluginManifest> {
    let mut rows = catalog.rows.iter().filter(|row| row.manifest_path == path);
    let row = rows.next()?;
    if rows.next().is_some() {
        return None;
    }
    manifest(catalog, row)
}
