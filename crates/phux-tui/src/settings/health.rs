//! Read-only evidence from accepted native builders, NOT another plugin loader
//! or health authority. The common projector receives this caller's complete
//! registration set; configured intent and installed declarations stay distinct.
use phux_plugin::catalog::{
    CatalogEntry, CatalogSnapshot, Contribution, ContributionId, ContributionKind,
};
use phux_plugin::health::{ContributionOverride, ContributionState, ContributionSupport};
use std::collections::BTreeSet;

pub(crate) const SUPPORTED_KINDS: &[ContributionKind] = &[
    ContributionKind::Action,
    ContributionKind::Pane,
    ContributionKind::Profile,
    ContributionKind::Sidebar,
    ContributionKind::Widget,
    ContributionKind::Theme,
];

pub(crate) struct NativeHealth {
    pub configured: CatalogSnapshot,
    pub rejected: Option<String>,
    pub registered: BTreeSet<ContributionId>,
    pub overrides: Vec<ContributionOverride>,
}
impl NativeHealth {
    pub(crate) fn empty(catalog: &CatalogSnapshot) -> Self {
        Self {
            configured: catalog.clone(),
            rejected: None,
            registered: BTreeSet::new(),
            overrides: Vec::new(),
        }
    }
    pub(super) fn observe(settings: &super::TuiSettings) -> Self {
        let mut evidence = Self::empty(&settings.catalog);
        evidence.registered.extend(
            settings
                .plugin_actions
                .iter()
                .filter(|action| action.plugin_id != crate::lua::PLUGIN)
                .map(|action| ContributionId::action(&action.plugin_id, &action.action_id)),
        );
        evidence
            .registered
            .extend(settings.plugin_panes.iter().map(|pane| {
                ContributionId::new(ContributionKind::Pane, &pane.plugin_id, &pane.pane_id)
            }));
        evidence
            .registered
            .extend(crate::attach::plugin_profiles::registered_ids(
                &settings.catalog,
                &settings.plugin_panes,
            ));
        evidence.observe_sidebar(settings);
        evidence.observe_widgets(settings);
        evidence.observe_themes(settings);
        evidence.overrides = settings
            .catalog
            .entries
            .iter()
            .filter_map(|entry| evidence.exception(entry))
            .collect();
        evidence
    }
    fn observe_sidebar(&mut self, settings: &super::TuiSettings) {
        let declared = settings.catalog.manifests.iter().flat_map(|manifest| {
            manifest
                .sidebar
                .iter()
                .map(move |section| (&manifest.id, section))
        });
        for (actual, (plugin, section)) in settings.plugin_sidebar.iter().zip(declared) {
            let expected = crate::render::chrome::sidebar_sections::PluginSectionSpec {
                title: section.title.clone(),
                format: section.format.clone(),
                rows: section.rows,
            };
            if actual == &expected {
                self.registered.insert(ContributionId::new(
                    ContributionKind::Sidebar,
                    plugin,
                    &section.id,
                ));
            }
        }
    }
    fn observe_widgets(&mut self, settings: &super::TuiSettings) {
        if settings
            .status_bar
            .as_ref()
            .is_none_or(crate::render::chrome::status_bar::StatusBarPainter::is_error_line)
        {
            return;
        }
        let kinds =
            crate::render::chrome::status_bar::widgets::WidgetRegistry::with_builtins().kinds();
        // The native composed bar appends every shared-validated contribution.
        // An error-line replacement above contains NONE of those widgets.
        for manifest in &settings.catalog.manifests {
            for widget in &manifest.widgets {
                let spec = phux_config::WidgetSpec {
                    kind: widget.kind.clone(),
                    opts: widget.opts.clone(),
                };
                if kinds.contains(&widget.kind.as_str())
                    && phux_config::widget::validate(&spec).is_ok()
                {
                    self.registered.insert(ContributionId::new(
                        ContributionKind::Widget,
                        &manifest.id,
                        &widget.id,
                    ));
                }
            }
        }
    }
    fn observe_themes(&mut self, settings: &super::TuiSettings) {
        // This is the native name resolver's actual catalog, including managed
        // names shadowing plugin names. It is NOT package provenance evidence.
        for theme in phux_config::theme::catalog(&settings.catalog.manifests) {
            if let phux_config::theme::ThemeSource::Plugin { plugin } = theme.source {
                self.registered.insert(ContributionId::new(
                    ContributionKind::Theme,
                    plugin,
                    theme.name,
                ));
            }
        }
    }
    fn exception(&self, entry: &CatalogEntry) -> Option<ContributionOverride> {
        let (support, state, reason) = match &entry.contribution {
            Contribution::Link(_) => (
                ContributionSupport::Unsupported,
                Some(ContributionState::Inactive),
                "TUI links copy or use approved OS URLs; manifest link-handler callbacks are not installed",
            ),
            Contribution::Agent(_) => (
                ContributionSupport::Unsupported,
                Some(ContributionState::Inactive),
                "TUI agents come from subscribed native pane records; declarative manifest agent facts are not instantiated",
            ),
            Contribution::Action(_) if entry.id.plugin == crate::lua::PLUGIN => (
                ContributionSupport::Unsupported,
                Some(ContributionState::Inactive),
                "The existing Lua compatibility action dispatcher reserves this action namespace; it is not another package identity",
            ),
            Contribution::Action(action)
                if action.protocol == phux_config::plugin::ActionProtocol::Legacy =>
            {
                (
                    ContributionSupport::Partial,
                    None,
                    "Native legacy launch row is registered, but the shared legacy runner still resolves mutable config; snapshot-bound legacy execution API is unavailable",
                )
            }
            Contribution::Profile(profile) => return self.profile_exception(entry, profile),
            _ if !self.registered.contains(&entry.id) => (
                ContributionSupport::Supported,
                Some(ContributionState::Inactive),
                inactive_reason(entry),
            ),
            _ => return None,
        };
        Some(exception(entry, support, state, reason))
    }
    fn profile_exception(
        &self,
        entry: &CatalogEntry,
        profile: &phux_config::plugin::PluginManifestProfile,
    ) -> Option<ContributionOverride> {
        if !self.registered.contains(&entry.id) {
            return Some(exception(
                entry,
                ContributionSupport::Unsupported,
                Some(ContributionState::Inactive),
                "Native profile launch requires 1..16 hostable declared pane roles; no agent-only/event-only profile executor exists in TUI",
            ));
        }
        if !profile.agents.is_empty() || !profile.events.is_empty() || !profile.actions.is_empty() {
            return Some(exception(
                entry,
                ContributionSupport::Partial,
                None,
                "Only pane roles are composed by this native profile registration; agent/event execution and profile-specific action surfaces are not instantiated by TUI (actions remain in the ordinary palette)",
            ));
        }
        None
    }
}
const fn inactive_reason(entry: &CatalogEntry) -> &'static str {
    match entry.id.kind {
        ContributionKind::Sidebar => {
            "Not in the actual native sidebar specifications (shared four-section cap)"
        }
        ContributionKind::Widget => {
            "Not in the composed native status bar; the bar was absent/replaced by an error line or this widget variant did not build"
        }
        ContributionKind::Theme => {
            "Not registered in the native theme name resolver; another plugin/managed theme shadows this name"
        }
        _ => "Not in this caller's actual native launch registrations",
    }
}
fn exception(
    entry: &CatalogEntry,
    support: ContributionSupport,
    state: Option<ContributionState>,
    reason: &str,
) -> ContributionOverride {
    ContributionOverride {
        id: entry.id.clone(),
        support,
        state,
        reason: reason.into(),
    }
}
