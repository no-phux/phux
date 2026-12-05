//! One deterministic normalized catalog for frontend adapters.
use crate::catalog_diagnostics::validate_contributions;
pub use crate::catalog_identity::{ContributionId, ContributionKind};
use crate::catalog_projection::project_platforms;
use phux_config::plugin::{self, PluginConfigEntry, PluginManifest, platforms_allow};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Private adapter admission must capture this generation before launching work.
pub type CatalogGeneration = u64;

/// Normalized contribution. Adapters explicitly report unsupported variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "declaration", rename_all = "snake_case")]
pub enum Contribution {
    /// Executable action.
    Action(plugin::PluginManifestAction),
    /// Pane template.
    Pane(plugin::PluginManifestPane),
    /// Composition profile.
    Profile(plugin::PluginManifestProfile),
    /// Link handler.
    Link(plugin::PluginManifestLinkHandler),
    /// Sidebar section.
    Sidebar(plugin::PluginManifestSidebar),
    /// Status widget.
    Widget(plugin::PluginManifestWidget),
    /// Theme directory.
    Theme(plugin::PluginManifestTheme),
    /// Declarative agent facts.
    Agent(plugin::PluginManifestAgent),
}

/// One usable platform-compatible declaration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogEntry {
    /// Namespaced identity.
    pub id: ContributionId,
    /// Original immutable package root for invocation.
    pub plugin_root: PathBuf,
    /// Typed normalized declaration.
    pub contribution: Contribution,
}

/// Configured rows are retained even when no contributions can be activated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogRow {
    /// Configured path, including missing/invalid manifests.
    pub manifest_path: PathBuf,
    /// Identity if parsing succeeded.
    pub plugin_id: Option<String>,
    /// Configuration intent.
    pub enabled: bool,
    /// Observed catalog availability.
    pub status: CatalogStatus,
    /// Precise invalid/conflict/unsupported reason.
    pub diagnostics: Vec<String>,
    /// Invalid presentation declarations omitted from entries/manifests. These
    /// reject a replacement generation without hiding other valid declarations.
    #[serde(default)]
    pub invalid_contributions: Vec<String>,
    /// Platform-excluded declarations and profiles with unavailable dependencies.
    #[serde(default)]
    pub unavailable_contributions: Vec<ContributionId>,
}

/// Availability, distinct from runtime activation/health.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogStatus {
    /// Usable declarations.
    Ready,
    /// Explicitly disabled.
    Disabled,
    /// Manifest could not be read/validated.
    Invalid,
    /// Plugin opted out on this platform.
    Unsupported,
    /// Duplicate identity; no claimant is admitted.
    Conflict,
}

/// Effective portable default after conflict and user-binding admission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortableShortcut {
    /// Canonical modifier chord.
    pub shortcut: String,
    /// Exact qualified action.
    pub action: ContributionId,
}

/// A whole generation. Preserve this snapshot while invocations reference it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogSnapshot {
    /// Adapter-assigned monotonically increasing generation.
    pub generation: CatalogGeneration,
    /// All configured rows, in config order.
    pub rows: Vec<CatalogRow>,
    /// Valid contributions in config then declaration order.
    pub entries: Vec<CatalogEntry>,
    /// Loaded ready manifests, also used by confined legacy Rune UI scripts.
    pub manifests: Vec<PluginManifest>,
}

impl CatalogSnapshot {
    /// Load configuration and preserve per-row failures instead of skipping them.
    /// # Errors
    /// Only configuration parsing failures; manifest failures remain rows.
    pub fn load(
        config_path: &Path,
        generation: CatalogGeneration,
    ) -> Result<Self, phux_config::ConfigError> {
        let config = phux_config::loader::load_from(config_path)?;
        Ok(Self::from_entries(config_path, &config.plugins, generation))
    }

    /// Build using already-loaded config entries without another config loader.
    #[must_use]
    pub fn from_entries(
        config_path: &Path,
        entries: &[PluginConfigEntry],
        generation: CatalogGeneration,
    ) -> Self {
        let mut snapshot = Self {
            generation,
            rows: Vec::new(),
            entries: Vec::new(),
            manifests: Vec::new(),
        };
        let loaded: Vec<_> = entries
            .iter()
            .map(|entry| load_row(config_path, entry))
            .collect();
        let mut counts = BTreeMap::new();
        for (row, manifest) in &loaded {
            if row.enabled
                && let Some(manifest) = manifest
            {
                *counts.entry(manifest.id.clone()).or_insert(0usize) += 1;
            }
        }
        for (mut row, manifest) in loaded {
            if let Some(manifest) = manifest {
                if row.enabled && counts.get(&manifest.id).copied().unwrap_or(0) > 1 {
                    row.status = CatalogStatus::Conflict;
                    row.diagnostics.push(format!(
                        "duplicate enabled plugin identity {:?}; all claimants refused",
                        manifest.id
                    ));
                }
                if row.status == CatalogStatus::Ready {
                    snapshot.add_manifest(&manifest);
                    snapshot.manifests.push(manifest);
                }
            }
            snapshot.rows.push(row);
        }
        snapshot.report_shortcut_conflicts();
        snapshot
    }

    /// An invalid enabled replacement must not displace a working generation.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.rows.iter().any(|row| {
            row.enabled
                && (matches!(row.status, CatalogStatus::Invalid | CatalogStatus::Conflict)
                    || !row.invalid_contributions.is_empty())
        })
    }

    /// Shared effective portable defaults: config-order first wins; user bindings
    /// and explicit unbindings (canonical chords in `occupied`) always win.
    #[must_use]
    pub fn effective_shortcuts(&self, occupied: &BTreeSet<String>) -> Vec<PortableShortcut> {
        let mut claimed = occupied.clone();
        let mut shortcuts = Vec::new();
        for entry in &self.entries {
            let Contribution::Action(action) = &entry.contribution else {
                continue;
            };
            let Some(shortcut) = &action.shortcut else {
                continue;
            };
            if claimed.insert(shortcut.clone()) {
                shortcuts.push(PortableShortcut {
                    shortcut: shortcut.clone(),
                    action: entry.id.clone(),
                });
            }
        }
        shortcuts
    }

    /// Exact action lookup, with no fallback to another plugin or later config.
    #[must_use]
    pub fn action(
        &self,
        plugin: &str,
        action: &str,
    ) -> Option<(&Path, &plugin::PluginManifestAction)> {
        self.entries.iter().find_map(|entry| {
            if entry.id.plugin != plugin
                || entry.id.local != action
                || entry.id.kind != ContributionKind::Action
            {
                return None;
            }
            if let Contribution::Action(action) = &entry.contribution {
                Some((entry.plugin_root.as_path(), action))
            } else {
                None
            }
        })
    }

    fn add_manifest(&mut self, manifest: &PluginManifest) {
        let mut add = |local: &str, contribution: Contribution| {
            self.entries.push(CatalogEntry {
                id: ContributionId {
                    plugin: manifest.id.clone(),
                    local: local.to_owned(),
                    kind: contribution.kind(),
                },
                plugin_root: manifest.plugin_root.clone(),
                contribution,
            });
        };
        for item in &manifest.actions {
            if platforms_allow(item.platforms.as_deref()) {
                add(&item.id, Contribution::Action(item.clone()));
            }
        }
        for item in &manifest.panes {
            if platforms_allow(item.platforms.as_deref()) {
                add(&item.id, Contribution::Pane(item.clone()));
            }
        }
        for item in &manifest.links {
            if platforms_allow(item.platforms.as_deref()) {
                add(&item.id, Contribution::Link(item.clone()));
            }
        }
        add_unfiltered(manifest, &mut add);
    }

    fn report_shortcut_conflicts(&mut self) {
        let mut seen: BTreeMap<String, ContributionId> = BTreeMap::new();
        for entry in &self.entries {
            let Contribution::Action(action) = &entry.contribution else {
                continue;
            };
            let Some(shortcut) = &action.shortcut else {
                continue;
            };
            if let Some(first) = seen.get(shortcut) {
                for row in &mut self.rows {
                    if row.plugin_id.as_deref() == Some(&entry.id.plugin) {
                        row.diagnostics.push(format!("shortcut {shortcut:?} conflicts with {:?}/{:?}; adapters keep first declaration, user bindings win", first.plugin, first.local));
                    }
                }
            } else {
                seen.insert(shortcut.clone(), entry.id.clone());
            }
        }
    }
}

fn add_unfiltered(manifest: &PluginManifest, add: &mut impl FnMut(&str, Contribution)) {
    for item in &manifest.profiles {
        add(&item.id, Contribution::Profile(item.clone()));
    }
    for item in &manifest.sidebar {
        add(&item.id, Contribution::Sidebar(item.clone()));
    }
    for item in &manifest.widgets {
        add(&item.id, Contribution::Widget(item.clone()));
    }
    for item in &manifest.themes {
        add(&item.name, Contribution::Theme(item.clone()));
    }
    for item in &manifest.agents {
        add(&item.id, Contribution::Agent(item.clone()));
    }
}

fn load_row(config: &Path, entry: &PluginConfigEntry) -> (CatalogRow, Option<PluginManifest>) {
    let path = plugin::resolve_manifest_path(&entry.manifest, config);
    let mut row = CatalogRow {
        manifest_path: path.clone(),
        plugin_id: None,
        enabled: entry.enabled,
        status: CatalogStatus::Invalid,
        diagnostics: Vec::new(),
        invalid_contributions: Vec::new(),
        unavailable_contributions: Vec::new(),
    };
    let mut manifest = match plugin::load_plugin_manifest(&path) {
        Ok(manifest) => manifest,
        Err(error) => {
            row.diagnostics.push(error.to_string());
            return (row, None);
        }
    };
    row.plugin_id = Some(manifest.id.clone());
    project_platforms(&mut manifest, &mut row);
    validate_contributions(&mut manifest, &mut row);
    row.status = if !entry.enabled {
        CatalogStatus::Disabled
    } else if !platforms_allow(manifest.platforms.as_deref()) {
        row.diagnostics
            .push("manifest excludes current platform".into());
        CatalogStatus::Unsupported
    } else {
        CatalogStatus::Ready
    };
    (row, Some(manifest))
}
