//! Reachable native shared-health viewer. Every configured/retained row has a
//! selectable detail; capacity errors are explicit, never silently dropped rows.
use super::health::{self, Capture};
use crate::desk::Desk;
use crate::ui::tokens::SheetWidth;
use crate::ui::{Paint, Sheet, Size, Tokens, button};
use rune::{El, col, text};

pub(super) const fn close(desk: &mut Desk) {
    desk.plugins.diagnostics_open = false;
}

pub(super) fn open(desk: &mut Desk) {
    health::refresh(desk);
    desk.plugins.diagnostics_open = true;
}

pub(super) fn sheet(desk: &Desk, t: &Tokens) -> Option<El> {
    if !desk.plugins.diagnostics_open {
        return None;
    }
    let contents = match &desk.plugins.health.capture {
        Some(Ok(capture)) => report(desk, capture, t),
        Some(Err(reason)) => words(format!("Shared extension health unavailable: {reason}"), t),
        None => words("No health snapshot captured; press Refresh.".into(), t),
    };
    let body = col()
        .key("extension-diagnostics")
        .w_full()
        .padding(t.space.sheet_pad)
        .gap(t.space.s2)
        .child(
            button(
                "extension-health-refresh",
                "Refresh health snapshot",
                rune_kit::ButtonVariant::Outline,
                Size::LARGE,
                t,
            )
            .on_press(health::refresh),
        )
        .child(contents)
        .child(super::recovery::view(desk, t))
        .child(recent(desk, t));
    Some(
        Sheet::new(
            "extension-diagnostics-sheet",
            "Extension Diagnostics",
            SheetWidth::Wide,
            close,
        )
        .build(desk, body, t),
    )
}

fn report(desk: &Desk, capture: &Capture, t: &Tokens) -> El {
    let report = &capture.report;
    let frontend = report.frontend.value.as_ref().map_or_else(|| report.frontend.reason.clone(), |f| format!("Rune native registration generation {}; matches supplied normalized source={}; rejected={:?}", f.generation, f.matches_configured_source, f.rejected));
    let mut body = col().w_full().gap(t.space.s2)
        .child(words(format!("{} · snapshot {} ms since epoch\n{frontend}\n{}\nRegistered does not mean a running command or pane process.\nPackage provenance: Unknown — no package-owner observation was supplied.\nServer activation: Unknown — this Client wrapper exposes no authenticated local peer PID; no cached/raw activation report was read.", desk.plugins.health.incarnation, report.projected_unix_ms, capture.source_note), t).key("extension-health-summary"));
    if let Some(index) = desk.plugins.health.selected {
        body = body.child(
            button(
                "extension-health-back",
                "All extension rows",
                rune_kit::ButtonVariant::Outline,
                Size::LARGE,
                t,
            )
            .on_press(|d: &mut Desk| {
                d.plugins.health.selected = None;
                d.plugins.health.details = None;
            }),
        );
        return body.child(detail(desk, capture, index, t));
    }
    if report.plugins.is_empty() {
        body = body.child(words(
            "No configured or retained extension rows. Native catalog observation is still known."
                .into(),
            t,
        ));
    }
    for (index, plugin) in report.plugins.iter().enumerate() {
        body = body.child(health_row(index, plugin, t));
    }
    body.children(report.errors.iter().map(|error| words(error.clone(), t)))
}

fn health_row(index: usize, plugin: &phux_plugin::health::PluginHealth, t: &Tokens) -> El {
    let validation = plugin
        .validation
        .value
        .map_or("unknown", |valid| if valid { "valid" } else { "invalid" });
    let label = format!(
        "{} · {:?} · validation={validation} · configured={} · enabled={}",
        plugin.plugin_id.as_deref().unwrap_or("unparsed extension"),
        plugin.catalog_status,
        plugin.configured,
        plugin.enabled
    );
    let face = col()
        .key(format!("extension-health-plugin-{index}"))
        .role("button")
        .focusable(true)
        .w_full()
        .padding(t.space.s2)
        .gap(t.space.s1)
        .radius(t.radius.sm)
        .fill(t.roles.layer.raised.paint())
        .child(words(label, t))
        .child(words(plugin.manifest_path.display().to_string(), t));
    t.kit
        .interactive(face)
        .on_press(move |d: &mut Desk| health::select(d, index))
}

fn detail(desk: &Desk, capture: &Capture, index: usize, t: &Tokens) -> El {
    let Some(plugin) = capture.report.plugins.get(index) else {
        return words("This diagnostic row is no longer selected.".into(), t);
    };
    let permissions = capture.ui_notes.iter().filter(|(id, _)| {
        plugin.plugin_id.as_ref() == Some(id)
            || plugin.retained_ui.iter().any(|ui| ui.plugin_id == *id)
    });
    col()
        .w_full()
        .gap(t.space.s2)
        .children(permissions.map(|(_, note)| words(note.clone(), t)))
        .child(
            words(desk.plugins.health.details.clone().unwrap_or_default(), t)
                .key("extension-health-details"),
        )
}

fn recent(desk: &Desk, t: &Tokens) -> El {
    let failures = desk.plugins.dialogue.iter().flat_map(|d| &d.failures);
    let notes = desk.plugins.actions.notes.iter().chain(failures).cloned();
    let retiring = desk.plugins.retiring.iter().map(|r| format!("Retiring {} generation {}: worker reaped={}, pending={}, cleanup queued={}, blocked={}. Private courier retained until exact cleanup settles.", r.scope.plugin, r.scope.generation, r.completed, r.pending.is_some(), r.cleanup.is_some(), r.blocked));
    let unresolved = desk
        .plugins
        .retiring
        .iter()
        .flat_map(|r| &r.unresolved)
        .map(|creation| {
            format!(
                "Unresolved native creation {}: {:?}; private courier remains pinned.",
                creation.request, creation.outcome
            )
        });
    col().w_full().children(
        notes
            .chain(retiring)
            .chain(unresolved)
            .map(|note| words(note, t)),
    )
}

fn words(value: String, t: &Tokens) -> El {
    text(value)
        .font(t.ty.mono)
        .color(t.roles.text.dim.paint())
        .wrap_anywhere()
}
