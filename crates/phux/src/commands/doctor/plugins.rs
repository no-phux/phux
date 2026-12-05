//! Doctor is a headless consumer of the common owner-sourced health projection.
use std::path::Path;
use std::time::Duration;

use phux_plugin::activation::{self, ActivationStatus, LiveObserver, Observation, ReloadStatus};
use phux_plugin::catalog::CatalogSnapshot;
use phux_plugin::health::{self, ContributionState, ContributionSupport, HealthReport};

use super::{Check, cli_runtime};

pub(super) fn check(socket: &Path) -> Check {
    let source = match CatalogSnapshot::load(&phux_config::loader::config_path(), 0) {
        Ok(source) => source,
        Err(error) => return Check::fail("plugins", error.to_string(), "run `phux config check`"),
    };
    let observation = cli_runtime().map_or_else(
        |_| activation::read_observation(&phux_config::instance::state_dir(), None),
        |runtime| runtime.block_on(observe(socket, &source)),
    );
    // Package and native-client owners have not supplied observations to this
    // headless call. Do not manufacture either from paths, manifests or logs.
    match health::project_health(&source, None, None, Some(&observation)) {
        Ok(report) => summarize(&report),
        Err(error) => Check::warn(
            "plugins",
            error.to_string(),
            "health could not be projected; inspect the catalog capacity or serialization diagnostic",
        ),
    }
}

async fn observe(socket: &Path, source: &CatalogSnapshot) -> Observation {
    let connection = tokio::time::timeout(
        Duration::from_secs(2),
        phux_client::attach::connection::Connection::connect(socket),
    )
    .await;
    let state = phux_config::instance::state_dir();
    let Ok(Ok(connection)) = connection else {
        return activation::read_observation(&state, None);
    };
    let Some(incarnation) = connection.server_id() else {
        return activation::read_observation(&state, None);
    };
    activation::read_observation(
        &state,
        Some(&LiveObserver {
            socket,
            server_incarnation: incarnation,
            peer_pid: connection.peer_pid(),
            source,
        }),
    )
}

pub(super) fn summarize(report: &HealthReport) -> Check {
    if !report.errors.is_empty() {
        return Check::fail(
            "plugins",
            brief(&report.errors),
            "inspect the rejected catalog/package/frontend source; retained working generations are not replacements",
        );
    }
    if let Some(error) = runtime_failure(report) {
        return Check::fail(
            "plugins",
            error,
            "inspect `phux plugin log --startup` and fix the failing command",
        );
    }
    let detail = describe(report);
    let warnings = warnings(report);
    if !warnings.is_empty() {
        return Check::warn(
            "plugins",
            format!("{detail}; {}", brief(&warnings)),
            "inspect the shared plugin health report for each owner; headless doctor never claims another frontend's activation",
        );
    }
    Check::pass("plugins", detail)
}

fn runtime_failure(report: &HealthReport) -> Option<String> {
    report
        .server
        .value
        .as_ref()?
        .entries
        .iter()
        .find(|entry| {
            matches!(
                entry.status,
                ActivationStatus::Error | ActivationStatus::GaveUp
            )
        })
        .map(|entry| {
            format!(
                "{}/{} {:?}: {}",
                entry.plugin_id, entry.entry_id, entry.status, entry.reason
            )
        })
}

fn describe(report: &HealthReport) -> String {
    let frontend = report.frontend.value.as_ref().map_or_else(
        || "frontend unknown".into(),
        |client| {
            format!(
                "calling frontend generation {} (matches intent: {})",
                client.generation, client.matches_configured_source
            )
        },
    );
    let server = report.server.value.as_ref().map_or_else(
        || format!("server activation unknown: {}", report.server.reason),
        |server| {
            format!(
                "local server generation {}, reload {:?} ({}/{})",
                server.generation, server.reload, server.reconciled, server.requested
            )
        },
    );
    format!(
        "{} configured; {frontend}; {server}",
        report
            .plugins
            .iter()
            .filter(|plugin| plugin.configured)
            .count()
    )
}

fn warnings(report: &HealthReport) -> Vec<String> {
    let mut warnings = Vec::new();
    match &report.server.value {
        None => warnings.push(report.server.reason.clone()),
        Some(server) if server.reload != ReloadStatus::Reconciled => warnings.push(format!(
            "reload {:?}; queued is not reconciled",
            server.reload
        )),
        Some(_) => {}
    }
    for plugin in &report.plugins {
        if plugin.package.value.is_none() {
            warnings.push(format!(
                "{}: package unknown ({})",
                plugin.manifest_path.display(),
                plugin.package.reason
            ));
        }
        if plugin.platform_supported.value == Some(false) {
            warnings.push(format!(
                "{}: {}",
                plugin.manifest_path.display(),
                plugin.platform_supported.reason
            ));
        }
        frontend_warnings(&mut warnings, plugin);
        runtime_warnings(&mut warnings, plugin);
    }
    warnings
}

fn frontend_warnings(warnings: &mut Vec<String>, plugin: &health::PluginHealth) {
    for contribution in plugin
        .contributions
        .iter()
        .chain(&plugin.retained_contributions)
    {
        if contribution.supported.value != Some(ContributionSupport::Supported) {
            warnings.push(format!(
                "{:?}: {}",
                contribution.id, contribution.supported.reason
            ));
        }
        if contribution.activation.value != Some(ContributionState::Active) {
            warnings.push(format!(
                "{:?}: {}",
                contribution.id, contribution.activation.reason
            ));
        }
    }
    for ui in plugin.ui.iter().chain(&plugin.retained_ui) {
        if ui.supported.value != Some(ContributionSupport::Supported)
            || ui.activation.value != Some(ContributionState::Active)
        {
            warnings.push(format!(
                "{} confined UI: {}; {}",
                ui.plugin_id, ui.supported.reason, ui.activation.reason
            ));
        }
    }
}

fn runtime_warnings(warnings: &mut Vec<String>, plugin: &health::PluginHealth) {
    for runtime in &plugin.runtime {
        if runtime.supported.value == Some(false) {
            warnings.push(format!(
                "{}: {}",
                runtime.entry_id, runtime.supported.reason
            ));
            continue;
        }
        if !matches!(
            runtime.activation.value,
            Some(ActivationStatus::Running | ActivationStatus::Active)
        ) {
            warnings.push(format!(
                "{} {} {:?}: {}",
                runtime.kind, runtime.entry_id, runtime.activation.value, runtime.activation.reason
            ));
        }
    }
}

fn brief(reasons: &[String]) -> String {
    let shown = reasons
        .iter()
        .take(6)
        .cloned()
        .collect::<Vec<_>>()
        .join("; ");
    let remaining = reasons.len().saturating_sub(6);
    if remaining == 0 {
        return shown;
    }
    format!("{shown}; +{remaining} further shared-report findings")
}

#[cfg(test)]
mod tests;
