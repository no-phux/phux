//! Reachable native extension diagnostics over the common `HealthReport`, not a
//! second health model. Every configured/retained row remains searchable.
use crate::attach::{connection::Connection, input_dispatch::DispatchCtx};
use crate::render::overlay::SelectItem;
use phux_plugin::health::{ContributionHealth, HealthFact, HealthReport, PluginHealth};

pub(in crate::attach) fn show_diagnostics(ctx: &mut DispatchCtx<'_>, conn: &Connection) {
    match super::health::report(ctx, conn) {
        Ok(report) => ctx.overlays.push(Box::new(
            crate::render::overlay::SelectList::new(
                "Extensions: health and registrations",
                diagnostic_items(&report),
                ctx.theme,
            )
            .with_placeholder("Search health; Active means registered, not running; Enter copies"),
        )),
        Err(error) => ctx
            .overlays
            .push(Box::new(crate::render::overlay::ToastOverlay::new(
                "Extension health unavailable",
                vec![error.to_string()],
                ctx.theme,
            ))),
    }
}
pub(in crate::attach) fn diagnostic_items(report: &HealthReport) -> Vec<SelectItem> {
    let mut lines = vec![
        format!("Configured normalized intent generation {}", report.configured_generation),
        "Frontend Active = registration in THIS caller, not a running action/pane; server event Active = installed hook, not execution success; runtime observations are not application readiness".into(),
        "Lua compatibility is attach-owned native behavior, not confined JavaScript and not another package identity".into(),
    ];
    observer_lines(&mut lines, report);
    lines.extend(
        report
            .errors
            .iter()
            .map(|error| format!("Health finding: {error}")),
    );
    for plugin in &report.plugins {
        plugin_lines(&mut lines, plugin);
    }
    let mut items = vec![complete_report_item(report)];
    items.extend(lines.iter().map(|fact| fact_item(fact)));
    items
}
fn complete_report_item(report: &HealthReport) -> SelectItem {
    match serde_json::to_string(report) {
        Ok(json) => SelectItem::new(
            "Copy complete shared health report (JSON)",
            crate::attach::resolved(
                "copy-text",
                std::collections::BTreeMap::from([("text".into(), toml::Value::String(json))]),
            ),
        ),
        Err(error) => fact_item(&format!(
            "Shared health report encoding unavailable: {error}"
        )),
    }
}
fn observer_lines(lines: &mut Vec<String>, report: &HealthReport) {
    match &report.frontend.value {
        Some(frontend) => {
            lines.push(format!(
                "Calling frontend generation {}: matches normalized intent={}; source={:?}",
                frontend.generation, frontend.matches_configured_source, report.frontend.source
            ));
            if let Some(reason) = &frontend.rejected {
                lines.push(format!("Last rejected frontend replacement (installed registrations retained): {reason}"));
            }
        }
        None => lines.push(format!(
            "Calling frontend: Unknown; {}",
            report.frontend.reason
        )),
    }
    let Some(server) = &report.server.value else {
        lines.push(format!(
            "Server activation: Unknown; {}",
            report.server.reason
        ));
        return;
    };
    lines.push(format!(
        "Server activation generation {}: {:?}; requested={} reconciled={}",
        server.generation, server.reload, server.requested, server.reconciled
    ));
    if let Some(rejected) = &server.rejected {
        lines.push(format!(
            "Server rejected attempt {}: {}",
            rejected.requested, rejected.reason
        ));
    }
    for entry in &server.entries {
        lines.push(format!(
            "Server observed {} / {} / {}: {:?}; pid={:?}; retry={:?}; {}",
            entry.plugin_id,
            entry.kind,
            entry.entry_id,
            entry.status,
            entry.pid,
            entry.retry_after_ms,
            entry.reason
        ));
    }
}
fn plugin_lines(lines: &mut Vec<String>, plugin: &PluginHealth) {
    let id = plugin
        .plugin_id
        .as_deref()
        .unwrap_or("unidentified manifest");
    lines.push(format!(
        "{id}: configured={} enabled={} catalog={:?} path={}",
        plugin.configured,
        plugin.enabled,
        plugin.catalog_status,
        plugin.manifest_path.display()
    ));
    lines.push(format!(
        "{id} versions: configured={}, frontend={}, package={}",
        value(&plugin.version),
        value(&plugin.frontend_version),
        value(&plugin.package_version)
    ));
    lines.push(format!(
        "{id} validation: {}; {}",
        value(&plugin.validation),
        plugin.validation.reason
    ));
    lines.push(format!(
        "{id} package provenance: {}; {}",
        value(&plugin.package),
        plugin.package.reason
    ));
    lines.push(format!(
        "{id} platform: {}; {}",
        value(&plugin.platform_supported),
        plugin.platform_supported.reason
    ));
    lines.extend(
        plugin
            .diagnostics
            .iter()
            .map(|diagnostic| format!("{id} diagnostic: {diagnostic}")),
    );
    lines.extend(
        plugin
            .contributions
            .iter()
            .map(|entry| contribution_line(entry, false)),
    );
    lines.extend(
        plugin
            .retained_contributions
            .iter()
            .map(|entry| contribution_line(entry, true)),
    );
    for ui in plugin.ui.iter().chain(&plugin.retained_ui) {
        lines.push(format!(
            "{} confined UI {:?}: {}; {}; registration={}; {}",
            ui.plugin_id,
            ui.contract,
            value(&ui.supported),
            ui.supported.reason,
            value(&ui.activation),
            ui.activation.reason
        ));
    }
    for runtime in &plugin.runtime {
        lines.push(format!(
            "{id} server {} {}: {}; {}; observed={:?}",
            runtime.kind,
            runtime.entry_id,
            value(&runtime.activation),
            runtime.activation.reason,
            runtime.observed
        ));
    }
}
fn contribution_line(entry: &ContributionHealth, retained: bool) -> String {
    format!(
        "{} / {:?} / {}{}: support={} ({}); registration={} ({}); unsupported effects={:?}; generation={:?}; root={}",
        entry.id.plugin,
        entry.id.kind,
        entry.id.local,
        if retained {
            " [retained previous declaration]"
        } else {
            ""
        },
        value(&entry.supported),
        entry.supported.reason,
        value(&entry.activation),
        entry.activation.reason,
        entry.unsupported_capabilities,
        entry.activation.generation,
        entry.plugin_root.display()
    )
}
fn value<T: std::fmt::Debug>(fact: &HealthFact<T>) -> String {
    fact.value
        .as_ref()
        .map_or_else(|| "Unknown".into(), |value| format!("{value:?}"))
}
fn fact_item(fact: &str) -> SelectItem {
    let text = crate::attach::plugin_session::dialog::display_text(fact, 2048);
    let action = crate::attach::resolved(
        "copy-text",
        std::collections::BTreeMap::from([("text".into(), toml::Value::String(text.clone()))]),
    );
    SelectItem::new(text, action)
}
