//! Headless adapter for the shared owner-sourced health report, never a decoder
//! of cached report files or an alternate activation interpretation.
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_config::plugin::PluginManifest;
use phux_plugin::activation::{self, LiveObserver, Observation};
use phux_plugin::catalog::{CatalogRow, CatalogSnapshot, CatalogStatus};
use phux_plugin::health::{HealthFact, HealthReport};

use super::{PackageEvidence, observe_packages};

struct Inspection {
    source: CatalogSnapshot,
    manifest_texts: std::collections::BTreeMap<std::path::PathBuf, String>,
    packages: Result<PackageEvidence, String>,
    report: HealthReport,
}

pub(super) fn run(
    name: Option<&str>,
    json: bool,
    inspect: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    match load(socket) {
        Ok(mut inspection) => {
            if let Err(error) = select(&mut inspection, name) {
                return super::fail(json, &error);
            }
            if json {
                return print_json(&inspection);
            }
            print_text(&inspection, inspect);
            ExitCode::SUCCESS
        }
        Err(error) => super::fail(json, &error),
    }
}
fn load(socket: Option<PathBuf>) -> Result<Inspection, String> {
    let path = phux_config::loader::config_path();
    let config = phux_config::loader::load_from(&path).map_err(|err| err.to_string())?;
    let source = CatalogSnapshot::from_entries(&path, &config.plugins, 0);
    let manifest_texts = config
        .plugins
        .iter()
        .zip(&source.rows)
        .map(|(entry, row)| {
            (
                row.manifest_path.clone(),
                entry.manifest.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let packages = observe_packages(&source);
    let owner = packages.as_ref().ok().map(PackageEvidence::as_observation);
    let observation = observe_local(&source, socket);
    let report =
        phux_plugin::health::project_health(&source, owner.as_ref(), None, Some(&observation))
            .map_err(|err| err.to_string())?;
    Ok(Inspection {
        source,
        manifest_texts,
        packages,
        report,
    })
}
fn observe_local(source: &CatalogSnapshot, socket: Option<PathBuf>) -> Observation {
    let state = phux_config::instance::state_dir();
    if socket.is_none() && remote_transport_selected() {
        return activation::read_observation(&state, None);
    }
    let socket = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    if phux_config::socket::refuse_dev_on_production(&socket).is_err() {
        return activation::read_observation(&state, None);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    runtime.map_or_else(
        |_| activation::read_observation(&state, None),
        |runtime| runtime.block_on(observe(&state, &socket, source)),
    )
}
fn remote_transport_selected() -> bool {
    ["PHUX_WS_ADDR", "PHUX_QUIC_ADDR"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

/// Read the activation observation, live from the server at `socket` when
/// it answers within two seconds, else from `state` alone.
pub(in crate::commands) async fn observe(
    state: &Path,
    socket: &Path,
    source: &CatalogSnapshot,
) -> Observation {
    let connection = tokio::time::timeout(
        Duration::from_secs(2),
        phux_client::attach::connection::Connection::connect(socket),
    )
    .await;
    let Ok(Ok(connection)) = connection else {
        return activation::read_observation(state, None);
    };
    let Some(incarnation) = connection.server_id() else {
        return activation::read_observation(state, None);
    };
    // The negotiated local connection remains alive throughout the shared read.
    activation::read_observation(
        state,
        Some(&LiveObserver {
            socket,
            server_incarnation: incarnation,
            peer_pid: connection.peer_pid(),
            source,
        }),
    )
}
fn select(inspection: &mut Inspection, name: Option<&str>) -> Result<(), String> {
    let Some(name) = name else {
        return Ok(());
    };
    inspection.report.plugins.retain(|plugin| {
        plugin.plugin_id.as_deref() == Some(name) || plugin.manifest_path.to_str() == Some(name)
    });
    if inspection.report.plugins.is_empty() {
        return Err(format!("no configured plugin matches {name}"));
    }
    Ok(())
}
fn print_json(inspection: &Inspection) -> ExitCode {
    let plugins = inspection.report.plugins.iter().map(|health| {
        let row = inspection.source.rows.iter().find(|row| row.manifest_path == health.manifest_path);
        row.map_or_else(|| serde_json::json!({"id": health.plugin_id, "manifest_path": health.manifest_path}),
            |row| legacy_row(inspection, row))
    }).collect::<Vec<_>>();
    let (available, reason, diagnostics) = match &inspection.packages {
        Ok(owner) => (
            true,
            "read-only package owner observed current intent",
            owner.diagnostics.clone(),
        ),
        Err(error) => (false, error.as_str(), Vec::new()),
    };
    crate::output::json(&serde_json::json!({
        "schema_version": 1, "plugins": plugins, "health": inspection.report,
        "package_observer": { "available": available, "source": "local-package-store/lock-v2",
            "reason": reason, "diagnostics": diagnostics },
    }))
}
fn legacy_row(inspection: &Inspection, row: &CatalogRow) -> serde_json::Value {
    let mut value = manifest_for_row(inspection, row).map_or_else(
        || serde_json::json!({
            "id": row.plugin_id, "name": null, "version": null, "min_phux_version": null,
            "description": null, "manifest": row.manifest_path, "manifest_path": row.manifest_path,
            "plugin_root": null, "enabled": row.enabled, "platforms": null, "build": null,
            "actions": null, "events": null, "panes": null, "links": null, "profiles": null, "ui": null,
        }),
        |manifest| super::json::plugin_json(&super::registry::RegistryEntry {
            key: "plugins", index: 0,
            manifest_text: inspection.manifest_texts.get(&row.manifest_path)
                    .cloned().unwrap_or_else(|| row.manifest_path.display().to_string()),
            manifest_path: row.manifest_path.clone(), enabled: row.enabled, manifest: manifest.clone(),
        }),
    );
    if let Some(text) = inspection.manifest_texts.get(&row.manifest_path) {
        value["manifest"] = serde_json::json!(text);
    }
    value["catalog_status"] = serde_json::json!(row.status);
    value["diagnostics"] = serde_json::json!(row.diagnostics);
    value
}
fn manifest_for_row<'a>(
    inspection: &'a Inspection,
    row: &CatalogRow,
) -> Option<&'a PluginManifest> {
    if let Ok(owner) = &inspection.packages
        && let Some(manifest) = owner.manifest(&row.manifest_path)
    {
        return Some(manifest);
    }
    if row.status != CatalogStatus::Ready {
        return None;
    }
    inspection
        .source
        .manifests
        .iter()
        .find(|manifest| Some(&manifest.id) == row.plugin_id.as_ref())
}

fn print_text(inspection: &Inspection, inspect: bool) {
    if inspection.report.plugins.is_empty() {
        outln!("No plugins configured. Install one with `phux plugin install SOURCE`.");
    }
    for plugin in &inspection.report.plugins {
        print_plugin(plugin, inspect);
    }
    print_fact("frontend", &inspection.report.frontend);
    print_server(&inspection.report);
    if inspect {
        print_server_records(&inspection.report);
    }
    if let Err(error) = &inspection.packages {
        outln!("package observer unknown: {}", encoded(error));
    }
    if let Ok(owner) = &inspection.packages {
        for diagnostic in &owner.diagnostics {
            outln!("package diagnostic: {}", encoded(diagnostic));
        }
    }
    for error in &inspection.report.errors {
        outln!("health error: {}", encoded(error));
    }
}
fn print_plugin(plugin: &phux_plugin::health::PluginHealth, inspect: bool) {
    let id = plugin.plugin_id.as_deref().unwrap_or("<unresolved>");
    let version = plugin.version.value.as_deref().unwrap_or("version unknown");
    outln!(
        "{} {} ({}; catalog={})",
        encoded(id),
        encoded(version),
        if plugin.enabled {
            "enabled"
        } else {
            "disabled"
        },
        encoded(&plugin.catalog_status)
    );
    print_fact("package", &plugin.package);
    print_fact("package version", &plugin.package_version);
    if inspect {
        print_details(plugin);
    }
    for runtime in &plugin.runtime {
        outln!(
            "  runtime {}:{}",
            encoded(&runtime.kind),
            encoded(&runtime.entry_id)
        );
        print_fact("runtime activation", &runtime.activation);
        if inspect
            && runtime.kind == "startup"
            && let Some(id) = &plugin.plugin_id
        {
            let target = format!("{id}/{}", runtime.entry_id);
            outln!(
                "    log: phux plugin log --startup={}",
                shell_words::quote(&target)
            );
        }
        if let Some(observed) = &runtime.observed {
            outln!(
                "    retry_after_ms={} pid={}",
                encoded(&observed.retry_after_ms),
                encoded(&observed.pid)
            );
        }
    }
    for diagnostic in &plugin.diagnostics {
        outln!("  diagnostic: {}", encoded(diagnostic));
    }
}
fn print_details(plugin: &phux_plugin::health::PluginHealth) {
    print_fact("configured version", &plugin.version);
    print_fact("frontend version", &plugin.frontend_version);
    print_fact("validation", &plugin.validation);
    print_fact("platform support", &plugin.platform_supported);
    for entry in &plugin.contributions {
        outln!(
            "  contribution {}:{}",
            encoded(&entry.id.kind),
            encoded(&entry.id.local)
        );
        print_fact("support", &entry.supported);
        print_fact("native activation", &entry.activation);
    }
    for ui in &plugin.ui {
        outln!(
            "  confined ui {} contract={}",
            encoded(&ui.plugin_id),
            encoded(&ui.contract)
        );
        print_fact("ui support", &ui.supported);
        print_fact("ui activation", &ui.activation);
    }
}

fn print_server_records(report: &HealthReport) {
    if let Some(server) = &report.server.value {
        for entry in &server.entries {
            outln!("server runtime record: {}", encoded(entry));
        }
    }
}

fn print_server(report: &HealthReport) {
    match &report.server.value {
        Some(server) => outln!(
            "server generation={} requested={} reconciled={} reload={} [source={}]: {}",
            server.generation,
            server.requested,
            server.reconciled,
            encoded(&server.reload),
            encoded(&report.server.source),
            encoded(&report.server.reason)
        ),
        None => outln!(
            "server activation unknown [source={}]: {}",
            encoded(&report.server.source),
            encoded(&report.server.reason)
        ),
    }
}
fn print_fact<T: serde::Serialize>(label: &str, fact: &HealthFact<T>) {
    let value = fact
        .value
        .as_ref()
        .map_or_else(|| "unknown".to_owned(), encoded);
    outln!(
        "  {label}: {value} [source={}, generation={}]: {}",
        encoded(&fact.source),
        encoded(&fact.generation),
        encoded(&fact.reason)
    );
}
fn encoded<T: serde::Serialize + ?Sized>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "unrepresentable".to_owned())
}
