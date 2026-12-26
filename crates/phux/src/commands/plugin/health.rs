//! Headless adapter for the shared owner-sourced health report, never a decoder
//! of cached report files or an alternate activation interpretation.
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_config::plugin::{PluginConfigEntry, PluginManifest};
use phux_plugin::activation::{self, LiveObserver, Observation};
use phux_plugin::catalog::{CatalogRow, CatalogSnapshot, CatalogStatus};
use phux_plugin::health::{HealthFact, HealthReport};

use super::{PackageEvidence, observe_packages};
use crate::human::printable;

struct Inspection {
    source: CatalogSnapshot,
    configured: Vec<PluginConfigEntry>,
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
            if inspect {
                print_text(&inspection);
            } else {
                print_list(&inspection);
            }
            ExitCode::SUCCESS
        }
        Err(error) => super::fail(json, &error),
    }
}
fn load(socket: Option<PathBuf>) -> Result<Inspection, String> {
    let path = phux_config::loader::config_path();
    let config = phux_config::loader::load_from(&path).map_err(|err| err.to_string())?;
    let source = CatalogSnapshot::from_entries(&path, &config.plugins, 0);
    let packages = observe_packages(&source);
    let owner = packages.as_ref().ok().map(PackageEvidence::as_observation);
    let observation = observe_local(&source, socket)?;
    let report =
        phux_plugin::health::project_health(&source, owner.as_ref(), None, Some(&observation))
            .map_err(|err| err.to_string())?;
    Ok(Inspection {
        source,
        configured: config.plugins,
        packages,
        report,
    })
}
fn observe_local(source: &CatalogSnapshot, socket: Option<PathBuf>) -> Result<Observation, String> {
    if socket.is_none() && remote_transport_selected() {
        let state = phux_config::instance::state_dir();
        return Ok(activation::read_observation(&state, None));
    }
    let socket = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    let state = super::state_beside(&socket)?;
    if phux_config::socket::refuse_dev_on_production(&socket).is_err() {
        return Ok(activation::read_observation(&state, None));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    Ok(runtime.map_or_else(
        |_| activation::read_observation(&state, None),
        |runtime| runtime.block_on(observe(&state, &socket, source)),
    ))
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
    #[cfg(feature = "line2")]
    if phux_config::socket::is_line_two(socket) {
        return observe_two(state, socket, source).await;
    }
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
/// The same of a 2.0 server.
#[cfg(feature = "line2")]
async fn observe_two(state: &Path, socket: &Path, source: &CatalogSnapshot) -> Observation {
    let link = phux_client::blocks::Link::connect(socket, "phux");
    let Ok(Ok(link)) = tokio::time::timeout(Duration::from_secs(2), link).await else {
        return activation::read_observation(state, None);
    };
    let server = link.server();
    // It stays connected while the file is read.
    let observer = LiveObserver {
        socket,
        server_incarnation: server.as_bytes(),
        peer_pid: link.server_pid(),
        source,
    };
    activation::read_observation(state, Some(&observer))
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
    // Health rows retain config order even after selection. Consume each match
    // once: two entries for the same path can have different enabled states.
    let mut rows = inspection.source.rows.iter().zip(&inspection.configured);
    let mut plugins = Vec::with_capacity(inspection.report.plugins.len());
    for health in &inspection.report.plugins {
        let row = rows.find(|(row, _)| {
            row.manifest_path == health.manifest_path && row.enabled == health.enabled
        });
        plugins.push(match row {
            Some((row, entry)) => legacy_row(inspection, row, &entry.manifest),
            None => {
                serde_json::json!({"id": health.plugin_id, "manifest_path": health.manifest_path})
            }
        });
    }
    let (available, reason, diagnostics) = match &inspection.packages {
        Ok(owner) => (
            true,
            "read-only package owner observed current intent",
            owner.diagnostics.as_slice(),
        ),
        Err(error) => (false, error.as_str(), &[][..]),
    };
    crate::output::json(&serde_json::json!({
        "schema_version": 1, "plugins": plugins, "health": inspection.report,
        "package_observer": { "available": available, "source": "local-package-store/lock-v2",
            "reason": reason, "diagnostics": diagnostics },
    }))
}
fn legacy_row(inspection: &Inspection, row: &CatalogRow, path: &Path) -> serde_json::Value {
    let mut value = manifest_for_row(inspection, row).map_or_else(
        || serde_json::json!({
            "id": row.plugin_id, "name": null, "version": null, "min_phux_version": null,
            "description": null, "plugin_root": null, "platforms": null, "build": null,
            "agents": null, "widgets": null, "sidebar": null, "themes": null, "startup": null,
            "actions": null, "events": null, "panes": null, "links": null, "profiles": null, "ui": null,
        }),
        |manifest| serde_json::json!(manifest),
    );
    value["manifest"] = serde_json::json!(path);
    value["manifest_path"] = serde_json::json!(row.manifest_path);
    value["enabled"] = row.enabled.into();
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

fn print_list(inspection: &Inspection) {
    if inspection.report.plugins.is_empty() {
        outln!("No plugins configured. Install one with `phux plugin install SOURCE`.");
    }
    let mut rows = inspection.source.rows.iter();
    for plugin in &inspection.report.plugins {
        let row = rows
            .find(|row| row.manifest_path == plugin.manifest_path && row.enabled == plugin.enabled);
        let manifest = row.and_then(|row| manifest_for_row(inspection, row));
        for line in super::listing::lines(plugin, row, manifest) {
            outln!("{}", printable(&line));
        }
    }
    match &inspection.packages {
        Ok(owner) => {
            for diagnostic in &owner.diagnostics {
                outln!("{}", printable(diagnostic));
            }
        }
        Err(error) => outln!(
            "the installed packages cannot be read: {}",
            printable(error)
        ),
    }
    for error in &inspection.report.errors {
        outln!("{}", printable(error));
    }
}

fn print_text(inspection: &Inspection) {
    for plugin in &inspection.report.plugins {
        print_plugin(plugin);
    }
    print_fact("frontend", &inspection.report.frontend);
    print_server(&inspection.report);
    print_server_records(&inspection.report);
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
fn print_plugin(plugin: &phux_plugin::health::PluginHealth) {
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
    print_details(plugin);
    for runtime in &plugin.runtime {
        outln!(
            "  runtime {}:{}",
            encoded(&runtime.kind),
            encoded(&runtime.entry_id)
        );
        print_fact("runtime activation", &runtime.activation);
        if runtime.kind == "startup"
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
