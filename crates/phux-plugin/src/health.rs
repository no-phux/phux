//! One read-only projection of configuration, package, frontend and server facts.
//!
//! No observer is discovered here. Callers supply their actual owner snapshots;
//! absent evidence stays unknown and cannot erase facts from another owner.
use std::collections::BTreeSet;
use std::path::PathBuf;

use phux_config::plugin::Capability;
use serde::{Deserialize, Serialize};

use crate::activation::{ActivationStatus, EntryObservation, RejectedGeneration, ReloadStatus};
use crate::catalog::{CatalogSnapshot, CatalogStatus, ContributionId, ContributionKind};

mod frontend;
mod package;
mod project;
mod row;
pub use project::project_health;
#[cfg(test)]
mod tests;

/// Maximum configured plus retained rows in one projection.
pub const MAX_HEALTH_ROWS: usize = 1024;
/// Maximum current/retained/frontend/runtime contributions in one projection.
pub const MAX_HEALTH_CONTRIBUTIONS: usize = 8192;
/// Serialized size is checked with a bounded counting writer, without allocation.
pub const MAX_HEALTH_BYTES: usize = 4 * 1024 * 1024;

/// Where a fact was observed. A source label is not an authority credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HealthSource {
    /// The supplied normalized configuration snapshot.
    Catalog,
    /// A package owner's actual lock/linked/content observation.
    Package { observer: String },
    /// This caller's actual in-process adapter, not another client's inferred state.
    Frontend {
        adapter: String,
        incarnation: String,
    },
    /// Incarnation-fenced evidence admitted by the local observation reader.
    Server { incarnation: Vec<u8> },
    /// No suitable observer was supplied.
    Unavailable { observer: String },
}

/// Independent evidence. `None` means unknown, never false or healthy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthFact<T> {
    /// Actual observed value, if any.
    pub value: Option<T>,
    /// Owner of this observation.
    pub source: HealthSource,
    /// Generation in that owner's scope; never compared across owners.
    pub generation: Option<u64>,
    /// Precise bounded reason, including unsupported/unknown distinctions.
    pub reason: String,
}

/// Package provenance asserted only by the package owner, never by this projector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PackageState {
    /// Verified installed immutable revision, not merely a readable manifest.
    Installed { root: PathBuf, revision: String },
    /// Explicitly linked mutable development source.
    Linked { root: PathBuf },
    /// Owner verified that the configured package is missing.
    Missing,
    /// Owner encountered a broken publication/restore/content record.
    Failed,
}

/// One actual package-owner observation keyed to an exact configured manifest.
#[derive(Debug, Clone)]
pub struct PackageFact {
    /// Exact `CatalogRow.manifest_path`; no basename or lossy identity matching.
    pub manifest_path: PathBuf,
    /// Owner-observed identity, if known even when the configured reader is broken.
    pub plugin_id: Option<String>,
    /// Actual installed/linked/missing/error fact.
    pub state: PackageState,
    /// Actual package version, if the owner verified it.
    pub version: Option<String>,
    /// Why the package owner knows this fact, or its precise failure.
    pub reason: String,
}

/// Borrow a package owner's existing observation, not another registry/loader.
#[derive(Debug)]
pub struct PackageObservation<'a> {
    /// E.g. `local-package-store/lock-v2`.
    pub observer: &'a str,
    /// Optional package-owner observation generation, not a catalog generation.
    pub generation: Option<u64>,
    /// Actual observations. Missing or ambiguous records stay unknown.
    pub facts: &'a [PackageFact],
}

/// Adapter support is independent of registration/execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContributionSupport {
    /// This native adapter implements the declaration and requested capabilities.
    Supported,
    /// Declaration is usable, but some requested effects are explicitly unsupported.
    Partial,
    /// Adapter/platform cannot implement it; reason is mandatory in the output.
    Unsupported,
}

/// Native contribution registration, not a claim that an action/pane is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContributionState {
    /// Registered in this adapter's current native surfaces/launch registry.
    Active,
    /// Caller verified it is not registered.
    Inactive,
    /// Actual native activation failed.
    Failed,
    /// Actual owner cannot change this contribution until restart.
    RestartRequired,
}

/// Precise per-declaration exception (widget variant, permissions, failed launch).
#[derive(Debug, Clone)]
pub struct ContributionOverride {
    /// Exact typed declaration identity.
    pub id: ContributionId,
    /// Actual native support for this declaration.
    pub support: ContributionSupport,
    /// Optional observed failure/restart state. Active still requires registration
    /// in the supplied installed catalog and active set.
    pub state: Option<ContributionState>,
    /// Precise owner-supplied reason.
    pub reason: String,
}

/// Confined script-tier support; it is not a second plugin identity/registry.
#[derive(Debug, Clone)]
pub struct UiSupport {
    /// Whether the actual adapter/lab/permission tier supports these scripts.
    pub supported: bool,
    /// Precise native support/refusal reason (e.g. TUI has no confined JS tier).
    pub reason: String,
}

/// Per-plugin script-tier support/permission/initialization exception.
#[derive(Debug, Clone)]
pub struct UiOverride {
    /// Same plugin identity as the installed catalog and script instance table.
    pub plugin_id: String,
    /// Actual support, including partial script capability support.
    pub support: ContributionSupport,
    /// Actual script initialization failure/restart/registration exception.
    pub state: Option<ContributionState>,
    /// Precise owner diagnostic, including missing script capabilities if any.
    pub reason: String,
}

/// Facts from the calling client, captured together on its ordinary owner thread.
#[derive(Debug)]
pub struct FrontendObservation<'a> {
    /// `tui`, `rune`, or another real native adapter.
    pub adapter: &'a str,
    /// Non-authorizing diagnostic instance label, not a private admission token.
    pub incarnation: &'a str,
    /// Actual installed catalog; may retain a previous valid generation.
    pub catalog: &'a CatalogSnapshot,
    /// Declaration kinds actually implemented by this adapter.
    pub supported_kinds: &'a [ContributionKind],
    /// Effect capabilities actually implemented in this caller context.
    pub capabilities: &'a [Capability],
    /// Complete set of actually registered native contributions, not all manifests.
    pub active: &'a BTreeSet<ContributionId>,
    /// Actual per-entry support/failure/restart exceptions.
    pub overrides: &'a [ContributionOverride],
    /// Actual confined UI support, including an explicit unsupported reason.
    pub ui: UiSupport,
    /// Actual per-plugin script permission/capability/initialization exceptions.
    pub ui_overrides: &'a [UiOverride],
    /// Plugin IDs whose confined script tier is actually instantiated here.
    pub active_ui: &'a BTreeSet<String>,
    /// Actual most recent rejected replacement, if the owner retained this catalog.
    pub rejected: Option<&'a str>,
}

/// One native declaration, with typed identity and independently sourced facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContributionHealth {
    /// Identity includes the declaration kind.
    pub id: ContributionId,
    /// Exact root associated with this declaration/generation.
    pub plugin_root: PathBuf,
    /// Native support, never inferred from a valid manifest alone.
    pub supported: HealthFact<ContributionSupport>,
    /// Actual registration/failure/restart in this caller; unknown headlessly.
    pub activation: HealthFact<ContributionState>,
    /// Typed effects this context cannot provide.
    pub unsupported_capabilities: Vec<Capability>,
}

/// Confined `[ui]` facts use the same plugin identity and catalog generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiHealth {
    /// Explicit identity, including retained rows whose configured ID changed.
    pub plugin_id: String,
    /// Exact package root.
    pub plugin_root: PathBuf,
    /// Script contract version.
    pub contract: String,
    /// Native/lab support or explicit refusal reason.
    pub supported: HealthFact<ContributionSupport>,
    /// Actual script instance registration in this caller, not manifest existence.
    pub activation: HealthFact<ContributionState>,
}

/// Only validated server observation can supply a startup/hook runtime value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeHealth {
    /// Manifest-local identity.
    pub entry_id: String,
    /// `startup` or `event`.
    pub kind: String,
    /// Platform availability is catalog knowledge, not process liveness.
    pub supported: HealthFact<bool>,
    /// Running/stopped/backoff/gave-up/cap-skipped (or explicit unknown).
    pub activation: HealthFact<ActivationStatus>,
    /// Original bounded details only after validated observation admission.
    pub observed: Option<EntryObservation>,
}

/// A configured row is retained even when parsing, package or observers fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginHealth {
    /// Configured path or an explicitly retained frontend row's original path.
    pub manifest_path: PathBuf,
    /// Identity if the corresponding supplied catalog parsed it.
    pub plugin_id: Option<String>,
    /// False only for an observed retained frontend row removed from current intent.
    pub configured: bool,
    /// Current intent; false for a removed row, not proof retirement finished.
    pub enabled: bool,
    /// Current catalog availability, distinct from all runtime observations.
    pub catalog_status: CatalogStatus,
    /// Whether this row and all of its declarations validated successfully.
    pub validation: HealthFact<bool>,
    /// Catalog version; unknown when current manifest could not be loaded.
    pub version: HealthFact<String>,
    /// Version in the actual calling frontend's installed catalog, independently
    /// known even when a newer configured replacement was rejected.
    pub frontend_version: HealthFact<String>,
    /// Actual package-owner provenance; unknown without that owner.
    pub package: HealthFact<PackageState>,
    /// Actual package version, independently scoped from current catalog version.
    pub package_version: HealthFact<String>,
    /// Platform availability of the manifest itself.
    pub platform_supported: HealthFact<bool>,
    /// Current configured native contributions, including explicitly unavailable IDs.
    pub contributions: Vec<ContributionHealth>,
    /// Actual old-generation registrations retained by this calling frontend.
    pub retained_contributions: Vec<ContributionHealth>,
    /// Current script-tier declarations.
    pub ui: Vec<UiHealth>,
    /// Actual retained old-generation script tier.
    pub retained_ui: Vec<UiHealth>,
    /// Startup/event observations from the actual server owner only.
    pub runtime: Vec<RuntimeHealth>,
    /// Missing/invalid/platform/conflict findings remain visible, not dropped.
    pub diagnostics: Vec<String>,
}

/// Validated server observation metadata, never a headless frontend substitute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerHealth {
    /// Accepted generation in the matched server incarnation.
    pub generation: u64,
    /// Queued attempt; may not yet be reconciled.
    pub requested: u64,
    /// Completed attempt.
    pub reconciled: u64,
    /// Pending/reconciled/rejected/stopped distinction.
    pub reload: ReloadStatus,
    /// Working activation was retained after this rejected preparation.
    pub rejected: Option<RejectedGeneration>,
    /// Original supervisor observation time, not projection time.
    pub observed_unix_ms: u64,
    /// Original bounded runtime records, including recent removed-entry stops.
    pub entries: Vec<EntryObservation>,
}

/// This caller's installed catalog can be known even after a rejected replacement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontendHealth {
    /// Actual in-process catalog generation.
    pub generation: u64,
    /// Whether the installed source equals current configured intent.
    pub matches_configured_source: bool,
    /// Owner's actual rejection diagnostic, not guessed from mismatching files.
    pub rejected: Option<String>,
}

/// The single serializable health projection used by inspect/doctor/native clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthReport {
    /// Public report contract version.
    pub schema_version: u16,
    /// When this projection was built; individual facts retain their owner scope.
    pub projected_unix_ms: u64,
    /// Supplied current configuration snapshot generation.
    pub configured_generation: u64,
    /// Actual local server facts or a precise unknown reason.
    pub server: HealthFact<ServerHealth>,
    /// Actual calling frontend facts or explicit headless/unavailable unknown.
    pub frontend: HealthFact<FrontendHealth>,
    /// Configured rows, followed by distinct retained frontend rows.
    pub plugins: Vec<PluginHealth>,
    /// Known owner/validation failures. Empty is not an overall healthy verdict:
    /// independent unknown, partial, stopped or pending facts remain explicit.
    pub errors: Vec<String>,
}

/// Capacity/serialization errors are explicit instead of silently dropping rows.
#[derive(Debug, thiserror::Error)]
pub enum HealthReportError {
    /// Too many configured plus retained rows.
    #[error("extension health exceeds {MAX_HEALTH_ROWS} rows")]
    Rows,
    /// Too many declarations/runtime observations.
    #[error("extension health exceeds {MAX_HEALTH_CONTRIBUTIONS} contributions")]
    Contributions,
    /// Report cannot be represented inside the public encoded byte bound.
    #[error("extension health report unavailable: {0}")]
    Encoding(String),
}

impl<T> HealthFact<T> {
    fn known(
        value: T,
        source: HealthSource,
        generation: Option<u64>,
        reason: impl AsRef<str>,
    ) -> Self {
        Self {
            value: Some(value),
            source,
            generation,
            reason: bounded(reason.as_ref()),
        }
    }
    fn unknown(source: HealthSource, generation: Option<u64>, reason: impl AsRef<str>) -> Self {
        Self {
            value: None,
            source,
            generation,
            reason: bounded(reason.as_ref()),
        }
    }
}

fn unavailable(observer: &str) -> HealthSource {
    HealthSource::Unavailable {
        observer: observer.into(),
    }
}

fn bounded(reason: &str) -> String {
    reason
        .chars()
        .scan(0usize, |bytes, ch| {
            *bytes += ch.len_utf8();
            (*bytes <= 2048).then_some(ch)
        })
        .collect()
}
