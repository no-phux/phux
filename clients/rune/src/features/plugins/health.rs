//! Native consumer of the shared health projection. No package/process discovery,
//! replacement registry, or authority is inferred from diagnostic data.
use crate::desk::Desk;
use phux_plugin::health::{FrontendObservation, HealthReport, UiSupport, project_health};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
mod registrations;

pub(crate) struct State {
    pub(crate) incarnation: String,
    pub(crate) capture: Option<Result<Capture, String>>,
    pub(crate) selected: Option<usize>,
    pub(crate) details: Option<String>,
    pub(crate) recovery: super::recovery::State,
}
impl Default for State {
    fn default() -> Self {
        static NEXT_DIAGNOSTIC: AtomicU64 = AtomicU64::new(1);
        Self {
            incarnation: format!(
                "rune/{}/window-{}",
                std::process::id(),
                NEXT_DIAGNOSTIC.fetch_add(1, Ordering::Relaxed)
            ),
            capture: None,
            selected: None,
            details: None,
            recovery: super::recovery::State::default(),
        }
    }
}

pub(crate) struct Capture {
    pub(crate) report: HealthReport,
    pub(crate) ui_notes: Vec<(String, String)>,
    pub(crate) source_note: String,
}

pub(crate) struct UiObservation {
    pub(crate) support: UiSupport,
    pub(crate) overrides: Vec<phux_plugin::health::UiOverride>,
    pub(crate) active: BTreeSet<String>,
    pub(crate) notes: Vec<(String, String)>,
}
impl UiObservation {
    pub(crate) fn unsupported(reason: &str) -> Self {
        Self {
            support: UiSupport {
                supported: false,
                reason: reason.into(),
            },
            overrides: Vec::new(),
            active: BTreeSet::new(),
            notes: Vec::new(),
        }
    }
}

pub(crate) fn refresh(desk: &mut Desk) {
    desk.plugins.health.recovery.refresh();
    let capture = observe(desk);
    desk.plugins.health.capture = Some(capture);
    desk.plugins.health.selected = None;
    desk.plugins.health.details = None;
}

pub(crate) fn select(desk: &mut Desk, index: usize) {
    let details = desk
        .plugins
        .health
        .capture
        .as_ref()
        .and_then(|capture| capture.as_ref().ok())
        .and_then(|capture| capture.report.plugins.get(index))
        .map(|plugin| {
            serde_json::to_string_pretty(plugin).unwrap_or_else(|error| error.to_string())
        });
    if let Some(details) = details {
        desk.plugins.health.selected = Some(index);
        desk.plugins.health.details = Some(details);
    }
}

pub(crate) fn observe(desk: &Desk) -> Result<Capture, String> {
    let actions = &desk.plugins.actions;
    let installed = actions.snapshot.as_ref().ok_or_else(|| actions.rejected_reason.clone().unwrap_or_else(|| "No native catalog has been installed yet; frontend catalog evidence is unavailable.".into()))?;
    // The most recent parsed desired source can differ from the generation that
    // actually remains installed. Never re-open manifests in this observer.
    let configured = actions.rejected.as_ref().unwrap_or(installed);
    let (active, overrides) = registrations::observe(desk, installed);
    let ui = super::ui::health_observation(desk);
    let capabilities = desk.extension_effect_capabilities();
    let native = desk.native.is_none() && desk.phone.is_none();
    let frontend = FrontendObservation {
        adapter: "rune",
        incarnation: &desk.plugins.health.incarnation,
        catalog: installed,
        supported_kinds: if native { registrations::KINDS } else { &[] },
        capabilities: &capabilities,
        active: &active,
        overrides: &overrides,
        ui: ui.support,
        ui_overrides: &ui.overrides,
        active_ui: &ui.active,
        rejected: actions.rejected_reason.as_deref(),
    };
    // Runtime exposes negotiated HELLO but no authenticated peer PID through
    // this Client wrapper. Do not borrow a different client or read a raw file.
    let report = project_health(configured, None, Some(&frontend), None)
        .map_err(|error| error.to_string())?;
    let source_note = if actions.rejected.is_none() && actions.rejected_reason.is_some() {
        "Latest configuration could not be admitted. Configured comparison below is against the last installed normalized source, not the unreadable or invalid replacement."
    } else {
        "Configured source is the latest parsed intent; frontend generation is the actual installed native catalog. Generations belong to their independent owners."
    };
    Ok(Capture {
        report,
        ui_notes: ui.notes,
        source_note: source_note.into(),
    })
}
