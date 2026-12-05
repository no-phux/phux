//! Config-derived TUI state: built once per attach, swapped whole on reload.
//!
//! * `TuiSettings::load_tolerant` (attach): a malformed config never blocks
//!   attach; failures fall back to defaults with an error line on the bar.
//! * [`TuiSettings::load_strict`] (reload): any failure fails the whole
//!   reload and the previous settings stay.
//!
//! Sidebar geometry and the mouse gate are attach-time only.

use std::path::Path;
use std::time::Duration;

use crate::render::chrome::status_bar::widgets::WidgetError;
use phux_config::keybind::Resolver;
mod keys;
pub(crate) use keys::{build_resolver_from, keybind_error_line};
use phux_config::plugin::PluginManifest;
use phux_config::plugin::actions::{self, PluginActionEntry};
use phux_config::{Config, ConfigError, KeybindingsCfg, SidebarPosition};

use crate::attach::paint::SidebarEdge;
use crate::attach::plugin_panes::{self, PluginPaneEntry};
use crate::attach::plugin_sidebar;
use crate::render::chrome::sidebar::SidebarPainter;
use crate::render::chrome::sidebar_sections::PluginSectionSpec;
use crate::render::chrome::status_bar::StatusBarPainter;
use crate::render::{ChromeBreakpoints, Theme};

/// The which-key popup knobs (`[keybindings] which-key` /
/// `which-key-delay-ms`, phux-foz.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WhichKey {
    /// Whether the popup is armed at all.
    pub(crate) enabled: bool,
    /// How long the resolver may sit at a prefix before the popup shows.
    pub(crate) delay: Duration,
}

/// `[sidebar]`, folded to what the reservation math needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SidebarSettings {
    /// `[sidebar] enabled` -- the FIRST attach's seed for the runtime
    /// `toggle-sidebar` state, which lives on the loop, not here.
    pub(crate) enabled: bool,
    /// `[sidebar] rail`: keep the collapsed rail while the strip is off.
    pub(crate) rail: bool,
    /// `[sidebar] width`, in columns.
    pub(crate) width: u16,
    /// `[sidebar] position`, folded to the reservation's edge.
    pub(crate) edge: SidebarEdge,
    /// `[sidebar] agents-share`: percent of the body the Agents panel keeps
    /// whatever its population; `0` drops it.
    pub(crate) agents_share: u8,
}

/// Everything the TUI derives from the on-disk config, loaded before any
/// input can reach the loop (discovery surfaces never do config I/O).
pub struct TuiSettings {
    /// Plugin-merged snapshot and the resolver built from it. Both are
    /// required, including when a failed load falls back to shipped defaults.
    pub(crate) keybindings: KeybindingsCfg,
    /// The resolver built from `keybindings`; never paired with another snapshot.
    pub(crate) resolver: Resolver,
    /// Single source of truth for chrome + overlay colors.
    pub(crate) theme: Theme,
    /// The responsive-chrome thresholds.
    pub(crate) chrome: ChromeBreakpoints,
    /// Status-bar painter, or `None` when the config composes an
    /// empty bar (the driver then reclaims the bar row).
    pub(crate) status_bar: Option<StatusBarPainter>,
    /// Palette rows + manifest `keys` merged into the prefix
    /// table.
    pub(crate) plugin_actions: Vec<PluginActionEntry>,
    /// Shared effective generation; invalid replacements retain this snapshot.
    pub(crate) catalog: phux_plugin::catalog::CatalogSnapshot,
    /// Compatibility script accepted with this exact settings generation.
    pub(crate) lua_path: Option<std::path::PathBuf>,
    /// The hostable pane entries committing `plugin-pane`.
    pub(crate) plugin_panes: Vec<PluginPaneEntry>,
    /// Enabled plugins' `[[sidebar]]` sections.
    pub(crate) plugin_sidebar: Vec<PluginSectionSpec>,
    /// `[[sessions]]`: the colour each named session is drawn in. Live on
    /// reload.
    pub(crate) sessions: Vec<phux_config::SessionConfigEntry>,
    /// The which-key popup knobs.
    pub(crate) which_key: WhichKey,
    /// `[sidebar]` geometry; attach-time only.
    pub(crate) sidebar: SidebarSettings,
    /// `[sidebar]` hosts keys: the machine-segment provider; attach-time only.
    pub(crate) hosts: crate::attach::hosts::HostsSettings,
    /// The global `defaults.mouse` gate the `RawModeGuard` install reads;
    /// attach-time only.
    pub(crate) mouse_capture: bool,
    /// `defaults.clipboard-write`: what a pane's OSC 52 write does
    /// (ADR-0158). Live on reload.
    pub(crate) clipboard_write: phux_config::ClipboardWrite,
    /// `defaults.clipboard-read`: what a pane's OSC 52 read does. Live on
    /// reload.
    pub(crate) clipboard_read: phux_config::ClipboardRead,
    /// `[notifications]`: agent notification delivery. Live on reload.
    pub(crate) notifications: phux_config::NotificationsCfg,
    /// `[chrome] title`: the outer window title format. Live on reload.
    pub(crate) outer_title: String,
    /// Whether any host names a theme: only then does a focus that crosses
    /// machines rebuild the chrome. Live on reload.
    pub(crate) host_themes: bool,
}

impl std::fmt::Debug for TuiSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TuiSettings")
            .field("keybindings", &self.keybindings)
            .field("theme", &self.theme)
            .field("chrome", &self.chrome)
            .field("status_bar", &self.status_bar.is_some())
            .field("plugin_actions", &self.plugin_actions.len())
            .field("plugin_panes", &self.plugin_panes.len())
            .field("plugin_sidebar", &self.plugin_sidebar.len())
            .field("sessions", &self.sessions.len())
            .field("which_key", &self.which_key)
            .field("sidebar", &self.sidebar)
            .field("hosts", &self.hosts)
            .field("mouse_capture", &self.mouse_capture)
            .field("clipboard_write", &self.clipboard_write)
            .field("clipboard_read", &self.clipboard_read)
            .field("notifications", &self.notifications)
            .field("outer_title", &self.outer_title)
            .field("host_themes", &self.host_themes)
            .finish_non_exhaustive()
    }
}

impl TuiSettings {
    /// Attach-time load with every failure degraded; a file that does not
    /// load yields the shipped defaults and the load error on the bar.
    #[must_use]
    pub(crate) fn load_tolerant() -> Self {
        let path = phux_config::loader::config_path();
        match phux_config::loader::load_from(&path) {
            Ok(cfg) => Self::tolerant_at(&cfg, Some(&path)),
            Err(err) => Self::without_config(&err),
        }
    }

    /// Reload: re-read the layered config at `path` strictly (same loader as
    /// attach).
    ///
    /// # Errors
    ///
    /// A single-problem message for a toast; never a partial result.
    pub fn load_strict(path: &Path) -> Result<Self, String> {
        let cfg = phux_config::loader::load_from(path).map_err(|err| err.to_string())?;
        Self::strict_at(&cfg, path)
    }

    /// A cache-cold sidebar painter carrying everything the config gives it.
    #[must_use]
    pub(crate) fn sidebar_painter(&self) -> SidebarPainter {
        SidebarPainter::new(self.theme)
            .with_plugin_specs(self.plugin_sidebar.clone())
            .with_agents_share(self.sidebar.agents_share)
            .with_session_colors(self.sessions.clone())
    }

    /// Re-read `path` and swap the reloadable subset in, or leave `self`
    /// untouched.
    ///
    /// # Errors
    ///
    /// The [`Self::load_strict`] message.
    pub(crate) fn reload_in_place(&mut self, path: &Path) -> Result<(), String> {
        let new = Self::load_strict(path)?;
        self.adopt_reload(new);
        Ok(())
    }

    /// Take the reloadable subset from `new` (sidebar geometry and the mouse
    /// gate take effect on the next attach).
    pub(crate) fn adopt_reload(&mut self, new: Self) {
        self.keybindings = new.keybindings;
        self.resolver = new.resolver;
        self.theme = new.theme;
        self.chrome = new.chrome;
        self.status_bar = new.status_bar;
        let generation = self.catalog.generation.saturating_add(1);
        self.catalog = new.catalog;
        self.catalog.generation = generation;
        self.lua_path = new.lua_path;
        self.plugin_actions = new.plugin_actions;
        self.plugin_panes = new.plugin_panes;
        self.plugin_sidebar = new.plugin_sidebar;
        self.sessions = new.sessions;
        self.which_key = new.which_key;
        self.clipboard_write = new.clipboard_write;
        self.clipboard_read = new.clipboard_read;
        self.notifications = new.notifications;
        self.outer_title = new.outer_title;
        self.host_themes = new.host_themes;
    }

    /// The seed when the config does not load: the shipped defaults, keys
    /// included (so `C-a d` still detaches), with the load error on the bar
    /// row instead of the configured status line.
    fn without_config(err: &ConfigError) -> Self {
        tracing::warn!(error = %err, "phux-config load failed; using shipped defaults");
        let defaults = phux_config::parse_with_defaults("", &phux_config::loader::config_path())
            .unwrap_or_else(|default_err| {
                tracing::error!(error = %default_err, "shipped defaults failed to parse");
                Config::default()
            });
        let mut settings = Self::tolerant_from(&defaults);
        let mut status_bar = StatusBarPainter::error_line(config_error_line(err));
        status_bar.set_theme(&settings.theme);
        settings.status_bar = Some(status_bar);
        settings
    }

    /// Build tolerantly: the bar degrades to the error-line painter, the
    /// resolver is lenient, and its diagnostics take the bar row unless a
    /// config error already does.
    #[must_use]
    pub(crate) fn tolerant_from(cfg: &Config) -> Self {
        Self::tolerant_at(cfg, None)
    }

    fn tolerant_at(cfg: &Config, path: Option<&Path>) -> Self {
        let source = path.map_or_else(phux_config::loader::config_path, Path::to_path_buf);
        let catalog = crate::attach::plugin_catalog::snapshot(cfg, &source);
        let manifests = crate::attach::plugin_catalog::manifests(&catalog);
        let mut status_bar = match compose_status_bar(cfg, &manifests) {
            Ok(painter) => painter,
            Err(err) => {
                tracing::warn!(error = %err, "status-bar build failed; surfacing on status bar");
                Some(StatusBarPainter::error_line(config_error_line(&err)))
            }
        };
        let lua = crate::lua::snapshot_at(cfg, &source);
        let mut plugin_actions = actions::entries_from_manifests(&manifests);
        plugin_actions.extend(lua.as_ref().map(crate::lua::entries).unwrap_or_default());
        let plugin_panes = plugin_panes::entries_from_manifests(&manifests);
        let plugin_sidebar = plugin_sidebar::specs_from_manifests(&manifests);
        let keybindings =
            match merged_keybindings(cfg, &plugin_actions, lua.as_ref(), &catalog, path) {
                Ok(bindings) => bindings,
                Err(error) => {
                    status_bar = Some(StatusBarPainter::error_line(config_error_line(&error)));
                    cfg.keybindings.clone()
                }
            };
        let (resolver, diagnostics) = build_resolver_from(&keybindings);
        if !diagnostics.is_empty()
            && !status_bar
                .as_ref()
                .is_some_and(StatusBarPainter::is_error_line)
        {
            status_bar = Some(StatusBarPainter::error_line(keybind_error_line(
                &diagnostics,
            )));
        }
        let theme = Theme::from_cfg(&viewed_theme(cfg), &manifests);
        Self::assemble(
            cfg,
            keybindings,
            resolver,
            status_bar,
            plugin_actions,
            (plugin_panes, plugin_sidebar),
            catalog,
        )
        .with_theme(theme)
        .with_lua_path(lua.as_ref().map(|loaded| loaded.path.clone()))
    }

    /// Build strictly: any widget or binding failure fails the build.
    ///
    /// # Errors
    ///
    /// The widget or keybinding error, rendered for a toast.
    #[cfg(test)]
    pub(crate) fn strict_from(cfg: &Config) -> Result<Self, String> {
        Self::strict_at(cfg, &phux_config::loader::config_path())
    }

    fn strict_at(cfg: &Config, path: &Path) -> Result<Self, String> {
        let catalog = crate::attach::plugin_catalog::snapshot(cfg, path);
        crate::attach::plugin_catalog::validate(&catalog)?;
        let manifests = crate::attach::plugin_catalog::manifests(&catalog);
        // Widget composition is the one post-parse validation step that can
        // still reject the config.
        let status_bar = compose_status_bar(cfg, &manifests).map_err(|err| err.to_string())?;
        let lua = crate::lua::snapshot_at(cfg, path);
        let mut plugin_actions = actions::entries_from_manifests(&manifests);
        plugin_actions.extend(lua.as_ref().map(crate::lua::entries).unwrap_or_default());
        let plugin_panes = plugin_panes::entries_from_manifests(&manifests);
        let plugin_sidebar = plugin_sidebar::specs_from_manifests(&manifests);
        let keybindings =
            merged_keybindings(cfg, &plugin_actions, lua.as_ref(), &catalog, Some(path))?;
        // Strict on purpose: reload is all-or-nothing. The refusal names the
        // binding, so the toast says which line of the file to fix.
        let (resolver, diagnostics) = Resolver::new_lenient(&keybindings);
        if let Some(diagnostic) = diagnostics.first() {
            return Err(diagnostic.to_string());
        }
        // A `[theme] name` that resolves to nothing is a config error too.
        let theme =
            Theme::resolve(&viewed_theme(cfg), &manifests).map_err(|err| err.to_string())?;
        Ok(Self::assemble(
            cfg,
            keybindings,
            resolver,
            status_bar,
            plugin_actions,
            (plugin_panes, plugin_sidebar),
            catalog,
        )
        .with_theme(theme)
        .with_lua_path(lua.as_ref().map(|loaded| loaded.path.clone())))
    }

    fn with_lua_path(mut self, path: Option<std::path::PathBuf>) -> Self {
        self.lua_path = path;
        self
    }

    /// Adopt `theme`, including the status bar's theme-derived colours: the
    /// attention chip rides the `attention` slot rather than a hardcoded SGR.
    fn with_theme(mut self, theme: Theme) -> Self {
        if let Some(sb) = self.status_bar.as_mut() {
            sb.set_theme(&theme);
        }
        self.theme = theme;
        self
    }

    /// The policy-independent tail of both builds; [`Self::with_theme`]
    /// supplies the theme, which the two builds resolve differently.
    fn assemble(
        cfg: &Config,
        keybindings: KeybindingsCfg,
        resolver: Resolver,
        status_bar: Option<StatusBarPainter>,
        plugin_actions: Vec<PluginActionEntry>,
        projections: (Vec<PluginPaneEntry>, Vec<PluginSectionSpec>),
        catalog: phux_plugin::catalog::CatalogSnapshot,
    ) -> Self {
        let (plugin_panes, plugin_sidebar) = projections;
        crate::attach::set_new_tab_after_current(cfg.chrome.new_tab_after_current);
        crate::attach::set_dim_unfocused(cfg.chrome.dim_unfocused);
        crate::attach::set_server_restores(cfg.restore.on_start);
        phux_client::session_order::set_recent_first(cfg.sidebar.recent_first);
        phux_config::pane_icon::learn(cfg.icons.clone());
        Self {
            which_key: WhichKey {
                enabled: keybindings.which_key,
                delay: Duration::from_millis(keybindings.which_key_delay_ms),
            },
            keybindings,
            resolver,
            theme: Theme::default(),
            chrome: ChromeBreakpoints::from_cfg(&cfg.chrome),
            status_bar,
            plugin_actions,
            plugin_panes,
            plugin_sidebar,
            catalog,
            lua_path: None,
            sessions: cfg.sessions.clone(),
            sidebar: SidebarSettings {
                enabled: cfg.sidebar.enabled,
                rail: cfg.sidebar.rail,
                width: cfg.sidebar.width,
                edge: sidebar_edge(cfg.sidebar.position),
                agents_share: cfg.sidebar.agents_share,
            },
            hosts: crate::attach::hosts::HostsSettings::from_cfg(&cfg.sidebar),
            mouse_capture: cfg.defaults.mouse,
            clipboard_write: cfg.defaults.clipboard_write,
            clipboard_read: cfg.defaults.clipboard_read,
            notifications: cfg.notifications,
            outer_title: cfg.chrome.title.clone(),
            host_themes: cfg.any_host_theme(),
        }
    }
}

/// `[theme]` as worn for the machine in view: its `[[remote]]` or `[host]`
/// theme when it names one, else `[theme]` unchanged.
fn viewed_theme(cfg: &Config) -> std::borrow::Cow<'_, phux_config::ThemeCfg> {
    use crate::attach::hosts::{AttachOrigin, viewed_host};
    match viewed_host() {
        None => std::borrow::Cow::Borrowed(&cfg.theme),
        Some(AttachOrigin::Local) => cfg.theme_for_host(None),
        Some(AttachOrigin::Remote(name)) => cfg.theme_for_host(Some(&name)),
    }
}

/// `[sidebar] position`, folded to the reservation's edge.
#[must_use]
pub(crate) const fn sidebar_edge(position: SidebarPosition) -> SidebarEdge {
    match position {
        SidebarPosition::Right => SidebarEdge::Right,
        SidebarPosition::Left => SidebarEdge::Left,
    }
}

/// Keybindings with plugin `keys` merged in (user config wins), cached.
fn merged_keybindings(
    cfg: &Config,
    plugin_actions: &[PluginActionEntry],
    lua: Option<&phux_lua::worker::Loaded>,
    catalog: &phux_plugin::catalog::CatalogSnapshot,
    path: Option<&Path>,
) -> Result<KeybindingsCfg, String> {
    let mut kb = cfg.keybindings.clone();
    actions::merge_plugin_bindings(&mut kb, plugin_actions);
    if let Some(lua) = lua {
        crate::lua::merge_bindings(&mut kb, lua);
    }
    let unbound = crate::attach::plugin_catalog::global_unbindings(path, lua)?;
    crate::attach::plugin_catalog::merge_shortcuts(&mut kb, catalog, &unbound);
    for problem in crate::render::overlay::copy_mode::set_copy_mode_keys(&kb.modes) {
        tracing::warn!("{problem}");
    }
    Ok(kb)
}

/// Compose the status-bar painter from a config plus enabled plugins'
/// manifests: the one path the tolerant and strict builds share. Plugin
/// widgets merge after the user's own. `Ok(None)` is an empty bar.
///
/// # Errors
///
/// The [`crate::render::chrome::status_bar::widgets::StatusBar::build`] error.
pub(crate) fn compose_status_bar(
    cfg: &Config,
    manifests: &[PluginManifest],
) -> Result<Option<StatusBarPainter>, WidgetError> {
    let registry = crate::render::chrome::status_bar::widgets::WidgetRegistry::with_builtins();
    // Invalid plugin contributions are dropped with a warning inside the
    // merge; a broken user config still fails the build.
    let mut status = cfg.status.clone();
    phux_config::widget::merge_widget_contributions(&mut status, manifests);
    let bar = crate::render::chrome::status_bar::widgets::StatusBar::build(&status, &registry)?;
    if bar.is_empty() {
        return Ok(None);
    }
    let mut painter = StatusBarPainter::new(bar, cfg.status.position.into());
    painter.set_prefix(cfg.keybindings.prefix.clone());
    Ok(Some(painter))
}

/// A one-line config error for the bar, pointing at `phux config check`
/// (which diagnoses; `config show` only renders).
pub(crate) fn config_error_line(err: &impl std::fmt::Display) -> String {
    format!("config error: {err} (run: phux config check)")
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
