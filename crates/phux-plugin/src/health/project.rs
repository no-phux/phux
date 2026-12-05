use std::io;

use super::*;
use crate::activation::{self, ActivationReport, Observation};
use crate::catalog::CatalogRow;

/// Project actual owner observations without loading manifests, locks or processes.
///
/// Missing observers remain independently unknown. Retained frontend registrations
/// remain visible even when a newer configured generation was rejected.
/// # Errors
/// Refuses oversized projections and unrepresentable paths instead of dropping rows.
pub fn project_health(
    configured: &CatalogSnapshot,
    packages: Option<&PackageObservation<'_>>,
    frontend: Option<&FrontendObservation<'_>>,
    server: Option<&Observation>,
) -> Result<HealthReport, HealthReportError> {
    preflight(configured, packages, frontend)?;
    let admitted = validated_server(configured, server);
    let mut report = HealthReport {
        schema_version: 1,
        projected_unix_ms: activation::unix_ms(),
        configured_generation: configured.generation,
        server: server_summary(configured, server, admitted),
        frontend: super::frontend::summary(configured, frontend),
        plugins: Vec::new(),
        errors: server_errors(server, admitted),
    };
    report
        .errors
        .extend(super::frontend::observation_errors(frontend));
    if let Some(reason) = report
        .frontend
        .value
        .as_ref()
        .and_then(|client| client.rejected.as_ref())
    {
        report.errors.push(bounded(&format!(
            "calling frontend rejected replacement: {reason}"
        )));
    }
    for row in &configured.rows {
        let mut plugin = project_row(row, true, configured, packages, frontend, admitted);
        super::frontend::populate(&mut plugin, row, configured, frontend);
        collect_errors(&mut report.errors, &plugin);
        report.plugins.push(plugin);
    }
    append_retained(&mut report, configured, packages, frontend, admitted);
    check_output(&report)?;
    Ok(report)
}

fn preflight(
    configured: &CatalogSnapshot,
    packages: Option<&PackageObservation<'_>>,
    frontend: Option<&FrontendObservation<'_>>,
) -> Result<(), HealthReportError> {
    let retained_rows = frontend.map_or(0, |client| client.catalog.rows.len());
    if configured.rows.len().max(retained_rows) > MAX_HEALTH_ROWS {
        return Err(HealthReportError::Rows);
    }
    if frontend.is_some_and(|client| {
        client
            .active
            .len()
            .max(client.active_ui.len())
            .max(client.overrides.len())
            .max(client.ui_overrides.len())
            > MAX_HEALTH_CONTRIBUTIONS
    }) {
        return Err(HealthReportError::Contributions);
    }
    let retained_entries = frontend.map_or(0, |client| declaration_count(client.catalog));
    if declaration_count(configured).max(retained_entries) > MAX_HEALTH_CONTRIBUTIONS {
        return Err(HealthReportError::Contributions);
    }
    if packages.is_some_and(|owner| owner.facts.len() > MAX_HEALTH_ROWS * 2) {
        return Err(HealthReportError::Rows);
    }
    Ok(())
}

fn declaration_count(catalog: &CatalogSnapshot) -> usize {
    let unavailable = catalog
        .rows
        .iter()
        .map(|row| row.unavailable_contributions.len())
        .sum::<usize>();
    let runtime = catalog
        .manifests
        .iter()
        .map(|manifest| {
            manifest.startup.len() + manifest.events.len() + usize::from(manifest.ui.is_some())
        })
        .sum::<usize>();
    catalog
        .entries
        .len()
        .saturating_add(unavailable)
        .saturating_add(runtime)
}

fn project_row(
    row: &CatalogRow,
    configured_row: bool,
    catalog: &CatalogSnapshot,
    packages: Option<&PackageObservation<'_>>,
    frontend: Option<&FrontendObservation<'_>>,
    server: Option<&ActivationReport>,
) -> PluginHealth {
    let version = super::row::manifest(catalog, row);
    let version = version.map_or_else(
        || {
            HealthFact::unknown(
                HealthSource::Catalog,
                Some(catalog.generation),
                "manifest version unavailable in this catalog",
            )
        },
        |manifest| {
            HealthFact::known(
                manifest.version.clone(),
                HealthSource::Catalog,
                Some(catalog.generation),
                "validated manifest version",
            )
        },
    );
    let (package, package_version) = super::package::facts(row, catalog, packages);
    let mut plugin = PluginHealth {
        manifest_path: row.manifest_path.clone(),
        plugin_id: row.plugin_id.clone(),
        configured: configured_row,
        enabled: configured_row && row.enabled,
        catalog_status: row.status,
        validation: validation_fact(row, catalog.generation),
        version,
        frontend_version: HealthFact::unknown(
            unavailable("frontend"),
            None,
            "frontend manifest version unknown without an installed catalog observer",
        ),
        package,
        package_version,
        platform_supported: platform_fact(row, catalog.generation),
        contributions: Vec::new(),
        retained_contributions: Vec::new(),
        ui: Vec::new(),
        retained_ui: Vec::new(),
        runtime: runtime_facts(row, catalog, server),
        diagnostics: row
            .diagnostics
            .iter()
            .map(|reason| bounded(reason))
            .collect(),
    };
    plugin.diagnostics.extend(
        row.invalid_contributions
            .iter()
            .map(|reason| bounded(reason)),
    );
    if !configured_row {
        plugin.diagnostics.push(
            "removed from current intent; retained in this frontend's installed catalog".into(),
        );
    }
    if frontend.is_none() {
        plugin.diagnostics.push(
            "frontend observer unavailable; another client's activity is not inferred".into(),
        );
    }
    plugin
}

fn append_retained(
    report: &mut HealthReport,
    configured: &CatalogSnapshot,
    packages: Option<&PackageObservation<'_>>,
    frontend: Option<&FrontendObservation<'_>>,
    server: Option<&ActivationReport>,
) {
    let Some(client) = frontend else {
        return;
    };
    for row in &client.catalog.rows {
        if configured
            .rows
            .iter()
            .any(|current| current.manifest_path == row.manifest_path)
        {
            continue;
        }
        let mut plugin = project_row(row, false, client.catalog, packages, frontend, server);
        super::frontend::populate(&mut plugin, row, configured, frontend);
        collect_errors(&mut report.errors, &plugin);
        report.plugins.push(plugin);
    }
}

fn validation_fact(row: &CatalogRow, generation: u64) -> HealthFact<bool> {
    let valid = !matches!(row.status, CatalogStatus::Invalid | CatalogStatus::Conflict)
        && row.invalid_contributions.is_empty();
    let reason = if valid {
        "row and declarations validated in the supplied catalog".into()
    } else {
        row.diagnostics.join("; ")
    };
    HealthFact::known(valid, HealthSource::Catalog, Some(generation), reason)
}

fn platform_fact(row: &CatalogRow, generation: u64) -> HealthFact<bool> {
    match row.status {
        CatalogStatus::Unsupported => HealthFact::known(
            false,
            HealthSource::Catalog,
            Some(generation),
            "manifest excludes this platform",
        ),
        CatalogStatus::Ready => HealthFact::known(
            true,
            HealthSource::Catalog,
            Some(generation),
            "manifest admitted on this platform; native support is separate",
        ),
        _ => HealthFact::unknown(
            HealthSource::Catalog,
            Some(generation),
            "platform availability not established by a ready manifest",
        ),
    }
}

fn validated_server<'a>(
    configured: &CatalogSnapshot,
    observation: Option<&'a Observation>,
) -> Option<&'a ActivationReport> {
    let Some(Observation::Current(report)) = observation else {
        return None;
    };
    if !activation::same_source(configured, &report.source) || !fresh(report) {
        return None;
    }
    Some(report)
}

fn fresh(report: &ActivationReport) -> bool {
    let now = activation::unix_ms();
    report.schema_version == 1
        && report.entries.len() <= activation::MAX_ENTRIES
        && report.observed_unix_ms <= now.saturating_add(1000)
        && u128::from(now.saturating_sub(report.observed_unix_ms))
            <= activation::MAX_AGE.as_millis()
}

fn server_summary(
    configured: &CatalogSnapshot,
    observation: Option<&Observation>,
    admitted: Option<&ActivationReport>,
) -> HealthFact<ServerHealth> {
    if let Some(report) = admitted {
        return HealthFact::known(
            ServerHealth {
                generation: report.generation,
                requested: report.requested,
                reconciled: report.reconciled,
                reload: report.reload,
                rejected: report.rejected.clone(),
                observed_unix_ms: report.observed_unix_ms,
                entries: report.entries.clone(),
            },
            HealthSource::Server {
                incarnation: report.server_incarnation.clone(),
            },
            Some(report.generation),
            "validated local incarnation/source/socket/peer observation; not application readiness",
        );
    }
    let reason = match observation {
        Some(Observation::Unknown { reason, .. }) => reason.clone(),
        Some(Observation::Current(report))
            if !activation::same_source(configured, &report.source) =>
        {
            "server observation belongs to another configured source".into()
        }
        Some(Observation::Current(_)) => {
            "server observation version/freshness/capacity no longer matches this context".into()
        }
        None => "server observer unavailable; runtime state unknown".into(),
    };
    HealthFact::unknown(unavailable("server"), None, reason)
}

fn server_errors(
    observation: Option<&Observation>,
    admitted: Option<&ActivationReport>,
) -> Vec<String> {
    let report = match observation {
        Some(Observation::Unknown { last, .. }) => last.as_deref().filter(|report| fresh(report)),
        _ => admitted,
    };
    let mut errors = report
        .and_then(|report| report.rejected.as_ref())
        .map_or_else(Vec::new, |rejected| {
            vec![bounded(&format!(
                "server rejected attempt {}: {}",
                rejected.requested, rejected.reason
            ))]
        });
    if let Some(report) = admitted {
        errors.extend(
            report
                .entries
                .iter()
                .filter(|entry| {
                    matches!(
                        entry.status,
                        ActivationStatus::Error | ActivationStatus::GaveUp
                    )
                })
                .map(|entry| {
                    bounded(&format!(
                        "server {}/{} {:?}: {}",
                        entry.plugin_id, entry.entry_id, entry.status, entry.reason
                    ))
                }),
        );
    }
    errors
}

fn runtime_facts(
    row: &CatalogRow,
    catalog: &CatalogSnapshot,
    server: Option<&ActivationReport>,
) -> Vec<RuntimeHealth> {
    let Some(manifest) = super::row::manifest(catalog, row) else {
        // Disabled/invalid rows lack captured canonical metadata. Qualified
        // tombstones remain in server.entries, not attached to a guessed root.
        return Vec::new();
    };
    let mut facts = Vec::new();
    for startup in &manifest.startup {
        let supported = phux_config::plugin::platforms_allow(startup.platforms.as_deref());
        facts.push(runtime_entry(
            manifest,
            &row.manifest_path,
            &startup.id,
            "startup",
            Some(supported),
            catalog.generation,
            server,
        ));
    }
    for event in &manifest.events {
        facts.push(runtime_entry(
            manifest,
            &row.manifest_path,
            &event.id,
            "event",
            Some(true),
            catalog.generation,
            server,
        ));
    }
    append_observed_runtime(
        &mut facts,
        manifest,
        &row.manifest_path,
        catalog.generation,
        server,
    );
    facts
}

fn append_observed_runtime(
    facts: &mut Vec<RuntimeHealth>,
    manifest: &phux_config::plugin::PluginManifest,
    path: &std::path::Path,
    generation: u64,
    server: Option<&ActivationReport>,
) {
    let Some(report) = server else {
        return;
    };
    let plugin_id = &manifest.id;
    for entry in report
        .entries
        .iter()
        .filter(|entry| entry.plugin_id == *plugin_id && entry.plugin_root == manifest.plugin_root)
    {
        if facts
            .iter()
            .any(|fact| fact.entry_id == entry.entry_id && fact.kind == entry.kind)
        {
            continue;
        }
        facts.push(runtime_entry(
            manifest,
            path,
            &entry.entry_id,
            &entry.kind,
            None,
            generation,
            server,
        ));
    }
}

fn runtime_entry(
    manifest: &phux_config::plugin::PluginManifest,
    path: &std::path::Path,
    id: &str,
    kind: &str,
    supported: Option<bool>,
    generation: u64,
    server: Option<&ActivationReport>,
) -> RuntimeHealth {
    let support = supported.map_or_else(
        || {
            HealthFact::unknown(
                HealthSource::Catalog,
                Some(generation),
                "observed retired entry has no current catalog platform declaration",
            )
        },
        |supported| {
            HealthFact::known(
                supported,
                HealthSource::Catalog,
                Some(generation),
                if supported {
                    "declaration admitted on this platform"
                } else {
                    "startup declaration excludes this platform"
                },
            )
        },
    );
    let plugin_id = &manifest.id;
    let entries: Vec<_> = server
        .filter(|report| runtime_declared(manifest, path, id, kind, &report.source))
        .into_iter()
        .flat_map(|report| &report.entries)
        .filter(|entry| {
            entry.plugin_id == *plugin_id
                && entry.plugin_root == manifest.plugin_root
                && entry.entry_id == id
                && entry.kind == kind
        })
        .take(2)
        .collect();
    let (activation, observed) = observed_runtime(&entries, supported != Some(false), server);
    RuntimeHealth {
        entry_id: id.into(),
        kind: kind.into(),
        supported: support,
        activation,
        observed,
    }
}

/// A retained row cannot borrow a current process through a same-root ID.
fn runtime_declared(
    expected: &phux_config::plugin::PluginManifest,
    path: &std::path::Path,
    id: &str,
    kind: &str,
    source: &CatalogSnapshot,
) -> bool {
    let Some(actual) = super::row::at_path(source, path) else {
        return false;
    };
    if actual.id != expected.id
        || actual.plugin_root != expected.plugin_root
        || actual.manifest_path != expected.manifest_path
    {
        return false;
    }
    match kind {
        "startup" => expected
            .startup
            .iter()
            .find(|entry| entry.id == id)
            .is_some_and(|entry| actual.startup.contains(entry)),
        "event" => expected
            .events
            .iter()
            .find(|entry| entry.id == id)
            .is_some_and(|entry| actual.events.contains(entry)),
        _ => false,
    }
}

fn observed_runtime(
    entries: &[&EntryObservation],
    supported: bool,
    report: Option<&ActivationReport>,
) -> (HealthFact<ActivationStatus>, Option<EntryObservation>) {
    if let (true, [entry], Some(report)) = (supported, entries, report) {
        return (
            HealthFact::known(
                entry.status,
                HealthSource::Server {
                    incarnation: report.server_incarnation.clone(),
                },
                Some(report.generation),
                &entry.reason,
            ),
            Some((*entry).clone()),
        );
    }
    (
        HealthFact::unknown(
            unavailable("server"),
            None,
            if supported {
                "no unique validated server owner observation for this entry"
            } else {
                "platform-excluded entry is not expected to run"
            },
        ),
        None,
    )
}

fn collect_errors(errors: &mut Vec<String>, plugin: &PluginHealth) {
    if plugin.validation.value == Some(false) {
        errors.push(bounded(&format!(
            "{}: {}",
            plugin.manifest_path.display(),
            plugin.diagnostics.join("; ")
        )));
    }
    if matches!(plugin.package.value, Some(PackageState::Failed))
        || plugin.enabled && matches!(plugin.package.value, Some(PackageState::Missing))
    {
        errors.push(bounded(&format!(
            "package {}: {}",
            plugin.manifest_path.display(),
            plugin.package.reason
        )));
    }
    for contribution in plugin
        .contributions
        .iter()
        .chain(&plugin.retained_contributions)
    {
        if contribution.activation.value == Some(ContributionState::Failed) {
            errors.push(bounded(&format!(
                "{:?}: {}",
                contribution.id, contribution.activation.reason
            )));
        }
    }
    for ui in plugin.ui.iter().chain(&plugin.retained_ui) {
        if ui.activation.value == Some(ContributionState::Failed) {
            errors.push(bounded(&format!(
                "{} confined UI: {}",
                ui.plugin_id, ui.activation.reason
            )));
        }
    }
}

struct Counter(usize);
impl io::Write for Counter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(bytes.len());
        if self.0 > MAX_HEALTH_BYTES {
            return Err(io::Error::other("encoded extension health exceeds 4 MiB"));
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn check_output(report: &HealthReport) -> Result<(), HealthReportError> {
    if report.plugins.len() > MAX_HEALTH_ROWS {
        return Err(HealthReportError::Rows);
    }
    let count = report
        .plugins
        .iter()
        .map(|plugin| {
            plugin.contributions.len()
                + plugin.retained_contributions.len()
                + plugin.ui.len()
                + plugin.retained_ui.len()
                + plugin.runtime.len()
        })
        .sum::<usize>();
    if count > MAX_HEALTH_CONTRIBUTIONS {
        return Err(HealthReportError::Contributions);
    }
    serde_json::to_writer(Counter(0), report)
        .map_err(|error| HealthReportError::Encoding(error.to_string()))
}
