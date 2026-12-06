//! Doctor is a headless consumer of the common owner-sourced health projection.
use std::path::Path;
use std::time::Duration;

use phux_plugin::activation::{self, ActivationStatus, LiveObserver, Observation, ReloadStatus};
use phux_plugin::catalog::CatalogSnapshot;
use phux_plugin::health::{self, ContributionState, ContributionSupport, HealthReport};

use super::{Check, Status, cli_runtime};
use crate::commands::plugin::{PackageEvidence, observe_packages};

pub(super) fn check(socket: &Path) -> Check {
    check_at(
        &phux_config::loader::config_path(),
        &phux_config::instance::state_dir(),
        socket,
    )
}

fn check_at(config: &Path, state: &Path, socket: &Path) -> Check {
    let source = match CatalogSnapshot::load(config, 0) {
        Ok(source) => source,
        Err(error) => return Check::fail("plugins", error.to_string(), "run `phux config check`"),
    };
    let observation = cli_runtime().map_or_else(
        |_| activation::read_observation(state, None),
        |runtime| runtime.block_on(observe(socket, state, &source)),
    );
    let packages = observe_packages(&source);
    let package_observation = packages.as_ref().ok().map(PackageEvidence::as_observation);
    // The package owner verifies provenance. Headless doctor still has no
    // calling frontend observer; server evidence cannot substitute for one.
    match health::project_health(
        &source,
        package_observation.as_ref(),
        None,
        Some(&observation),
    ) {
        Ok(report) => with_package_diagnostics(summarize(&report), &packages),
        Err(error) => Check::warn(
            "plugins",
            error.to_string(),
            "health could not be projected; inspect the catalog capacity or serialization diagnostic",
        ),
    }
}

fn with_package_diagnostics(mut check: Check, packages: &Result<PackageEvidence, String>) -> Check {
    let reasons = match packages {
        Ok(evidence) => evidence.diagnostics.as_slice(),
        Err(reason) => std::slice::from_ref(reason),
    };
    if reasons.is_empty() {
        return check;
    }
    let bounded: Vec<_> = reasons
        .iter()
        .map(|reason| bounded_owner_reason(reason))
        .collect();
    check.detail = format!("package owner: {}; {}", brief(&bounded), check.detail);
    if check.status == Status::Pass {
        check.status = Status::Warn;
    }
    check.hint.get_or_insert_with(|| "retry the package owner observation; inspect the named lock, publication or legacy snapshot diagnostic".into());
    check
}

fn bounded_owner_reason(reason: &str) -> String {
    let mut end = reason.len().min(2048);
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    reason[..end].to_owned()
}

async fn observe(socket: &Path, state: &Path, source: &CatalogSnapshot) -> Observation {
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

pub(super) fn summarize(report: &HealthReport) -> Check {
    if !report.errors.is_empty() {
        return Check::fail(
            "plugins",
            brief(&report.errors),
            "inspect the rejected catalog/package/frontend source; retained working generations are not replacements",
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
        "{} configured; {}; {frontend}; {server}",
        report
            .plugins
            .iter()
            .filter(|plugin| plugin.configured)
            .count(),
        package_counts(report)
    )
}

fn package_counts(report: &HealthReport) -> String {
    let installed = report
        .plugins
        .iter()
        .filter(|plugin| {
            matches!(
                plugin.package.value,
                Some(health::PackageState::Installed { .. })
            )
        })
        .count();
    let linked = report
        .plugins
        .iter()
        .filter(|plugin| {
            matches!(
                plugin.package.value,
                Some(health::PackageState::Linked { .. })
            )
        })
        .count();
    format!("{installed} installed, {linked} linked packages")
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
    if report
        .frontend
        .value
        .as_ref()
        .is_some_and(|client| !client.matches_configured_source)
    {
        warnings.push("calling frontend retains a catalog that differs from current intent".into());
    }
    for plugin in &report.plugins {
        if let Some(warning) = package_warning(plugin) {
            warnings.push(warning);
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

fn package_warning(plugin: &health::PluginHealth) -> Option<String> {
    let state = match &plugin.package.value {
        None => "unknown",
        Some(health::PackageState::Missing) => "missing",
        Some(health::PackageState::Failed) => "failed",
        Some(health::PackageState::Installed { .. } | health::PackageState::Linked { .. }) => {
            return None;
        }
    };
    Some(format!(
        "{}: package {state} ({})",
        plugin.manifest_path.display(),
        plugin.package.reason
    ))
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
mod private_server;
#[cfg(test)]
mod tests;
