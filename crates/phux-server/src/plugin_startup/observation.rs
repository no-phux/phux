//! One source-specific local report owned by the actual supervisor.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use phux_plugin::activation::{
    self, ActivationReport, EntryObservation, RejectedGeneration, ReloadStatus,
};
use phux_plugin::catalog::CatalogSnapshot;

use super::StartupCatalog;

pub(super) const HEARTBEAT: Duration = Duration::from_secs(5);
#[derive(Debug, Clone)]
pub(super) struct SharedObservation(Arc<Mutex<ObservationWriter>>);

impl SharedObservation {
    pub(super) fn lock(&self) -> MutexGuard<'_, ObservationWriter> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[derive(Debug)]
pub(super) struct ObservationWriter {
    state_dir: PathBuf,
    report: ActivationReport,
    queued: bool,
    processing: u64,
}

impl ObservationWriter {
    pub(super) fn shared(state: &Path, socket: &Path, incarnation: Vec<u8>) -> SharedObservation {
        let (socket_device, socket_inode) = activation::socket_identity(socket).unwrap_or_default();
        SharedObservation(Arc::new(Mutex::new(Self {
            state_dir: state.to_path_buf(),
            queued: false,
            processing: 0,
            report: ActivationReport {
                schema_version: 1,
                server_incarnation: incarnation,
                server_pid: i32::try_from(std::process::id()).unwrap_or(0),
                socket: socket.to_path_buf(),
                socket_device,
                socket_inode,
                observed_unix_ms: activation::unix_ms(),
                generation: 0,
                requested: 0,
                reconciled: 0,
                reload: ReloadStatus::Pending,
                rejected: None,
                source: empty_snapshot(),
                entries: Vec::new(),
            },
        })))
    }

    /// Coalesce outstanding doorbells. Pending is written before the queued ack.
    pub(super) fn queue_reload(&mut self) -> bool {
        if self.queued {
            return false;
        }
        self.queued = true;
        self.report.requested = self.report.requested.saturating_add(1);
        self.report.reload = ReloadStatus::Pending;
        self.publish();
        true
    }

    pub(super) const fn begin_reload(&mut self) {
        self.queued = false;
        self.processing = self.report.requested;
    }

    pub(super) fn reject(&mut self, reason: &str) {
        self.report.reload = if self.queued {
            ReloadStatus::Pending
        } else {
            ReloadStatus::Rejected
        };
        self.report.rejected = Some(RejectedGeneration {
            requested: self.processing,
            reason: bounded_reason(reason),
        });
        self.publish();
    }

    /// Verify bounds and state destinations *before* retiring a working owner.
    pub(super) fn prepare(&self, catalog: &StartupCatalog) -> Result<(), String> {
        prepare_catalog(catalog, &self.state_dir)
    }

    pub(super) fn reconciled(&mut self, catalog: &StartupCatalog) {
        self.report.generation = self.report.generation.saturating_add(1);
        self.report.source = catalog.snapshot.clone().unwrap_or_else(empty_snapshot);
        self.report.source.generation = self.report.generation;
        self.report.reconciled = self.processing;
        self.report.reload = if self.queued {
            ReloadStatus::Pending
        } else {
            ReloadStatus::Reconciled
        };
        self.report.rejected = None;
    }

    pub(super) fn update(&mut self, entries: Vec<EntryObservation>, stopped: bool) {
        self.report.entries = entries;
        if stopped {
            self.report.reload = ReloadStatus::Stopped;
        }
        self.publish();
    }

    pub(super) fn publish(&mut self) {
        self.report.observed_unix_ms = activation::unix_ms();
        if let Err(error) = activation::write_report(&self.state_dir, &self.report) {
            // A previous heartbeat expires; never paper over a failed publication.
            tracing::warn!(%error, "plugin activation observation could not be published");
        }
    }
}

/// Shared preflight for initial hook installation and live generation replacement.
pub(super) fn prepare_catalog(catalog: &StartupCatalog, state: &Path) -> Result<(), String> {
    phux_config::production::refuse_dev_on_production_state(state)?;
    if let Some(snapshot) = &catalog.snapshot {
        super::plan::validate_snapshot(snapshot)?;
    }
    check_capacity(catalog)?;
    prepare_startup_state(catalog, state)?;
    if let Some(hooks) = &catalog.hooks {
        for hook in &hooks.plugin_events {
            prepare_plugin_state(state, &hook.plugin_id)?;
        }
    }
    Ok(())
}

fn prepare_startup_state(catalog: &StartupCatalog, state: &Path) -> Result<(), String> {
    for spec in &catalog.admitted {
        prepare_plugin_state(state, &spec.plugin_id)?;
        super::spawn::create_dir_private(&phux_plugin::paths::startup_state_dir(
            state,
            &spec.plugin_id,
            &spec.startup_id,
        ))
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn prepare_plugin_state(state: &Path, plugin: &str) -> Result<(), String> {
    phux_plugin::paths::create_state_dir(&phux_plugin::paths::plugin_state_dir(state, plugin))
        .map_err(|error| error.to_string())
}

fn check_capacity(catalog: &StartupCatalog) -> Result<(), String> {
    let hook_count = catalog
        .hooks
        .as_ref()
        .map_or(0, |hooks| hooks.plugin_events.len());
    if catalog.admitted.len() > phux_config::plugin::MAX_STARTUP_ENTRIES
        || catalog.admitted.len() + catalog.skipped_cap.len() + hook_count > activation::MAX_ENTRIES
    {
        return Err("activation entries exceed bounded observation capacity".into());
    }
    // Reserve header/rejection space and a bounded recent retirement history.
    if catalog_capacity(catalog)? > activation::MAX_REPORT_BYTES - 65_536 {
        return Err("normalized activation source exceeds bounded observation capacity".into());
    }
    Ok(())
}

fn catalog_capacity(catalog: &StartupCatalog) -> Result<usize, String> {
    let mut size = serde_json::to_vec(&catalog.snapshot)
        .map_err(|error| error.to_string())?
        .len();
    for spec in catalog.admitted.iter().chain(&catalog.skipped_cap) {
        size = size.saturating_add(entry_capacity(
            &spec.plugin_id,
            &spec.startup_id,
            "startup",
            &spec.plugin_root,
            if catalog.admitted.contains(spec) {
                2048
            } else {
                64
            },
        )?);
    }
    if let Some(hooks) = &catalog.hooks {
        for hook in &hooks.plugin_events {
            size = size.saturating_add(entry_capacity(
                &hook.plugin_id,
                &hook.event_id,
                "event",
                &hook.plugin_root,
                128,
            )?);
        }
    }
    Ok(size)
}

fn entry_capacity(
    plugin: &str,
    id: &str,
    kind: &str,
    root: &Path,
    reason_bytes: usize,
) -> Result<usize, String> {
    let worst = EntryObservation {
        plugin_id: plugin.into(),
        entry_id: id.into(),
        kind: kind.into(),
        plugin_root: root.to_path_buf(),
        status: activation::ActivationStatus::RestartRequired,
        pid: Some(i32::MAX),
        retry_after_ms: Some(u64::MAX),
        // JSON escaping expands control characters sixfold at worst.
        reason: "\u{0001}".repeat(reason_bytes),
    };
    serde_json::to_vec(&worst)
        .map(|bytes| bytes.len())
        .map_err(|error| error.to_string())
}

const fn empty_snapshot() -> CatalogSnapshot {
    CatalogSnapshot {
        generation: 0,
        rows: Vec::new(),
        entries: Vec::new(),
        manifests: Vec::new(),
    }
}

pub(super) fn bounded_reason(reason: &str) -> String {
    reason
        .chars()
        .scan(0usize, |bytes, ch| {
            *bytes += ch.len_utf8();
            (*bytes <= 2048).then_some(ch)
        })
        .collect()
}
