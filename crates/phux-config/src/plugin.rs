//! Declarative plugin manifest parsing for phux config consumers.

pub mod actions;
mod invocation;
mod lint;
pub use invocation::{ActionProtocol, Capability};
mod loader;
mod lua;
mod profile;
mod ui;
mod validate;
pub(crate) mod version;

use std::path::{Path, PathBuf};

pub use lint::{DeadPluginEvent, dead_event, dead_events};
pub use loader::load_plugin_manifest;
use serde::{Deserialize, Serialize};
pub use ui::{parse_ui_contract, ui_contract_is_newer};
pub use version::{CURRENT_PHUX_VERSION, CURRENT_REX_API, OLDEST_REX_API};

/// The editor schema's root for `phux-plugin.toml`: a manifest as written.
pub(crate) fn manifest_schema() -> serde_json::Value {
    crate::json_schema::root::<loader::RawPluginManifest>()
}

/// A plugin declared in `config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginConfigEntry {
    /// Path to a `phux-plugin.toml` manifest.
    pub manifest: PathBuf,
    /// Whether this plugin is active for consumers that execute plugins.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Parsed `phux-plugin.toml` manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PluginManifest {
    /// Globally unique plugin id.
    pub id: String,
    /// Human-readable plugin name.
    pub name: String,
    /// Plugin package version.
    pub version: String,
    /// Oldest phux version the manifest targets.
    pub min_phux_version: String,
    /// Optional human-readable summary.
    pub description: Option<String>,
    /// Canonical manifest path.
    pub manifest_path: PathBuf,
    /// Directory containing the manifest.
    pub plugin_root: PathBuf,
    /// Supported platforms, when declared.
    pub platforms: Option<Vec<PluginPlatform>>,
    /// Build commands declared by the plugin.
    pub build: Vec<PluginManifestBuild>,
    /// Agent states declared by the plugin.
    pub agents: Vec<PluginManifestAgent>,
    /// Action entrypoints declared by the plugin.
    pub actions: Vec<PluginManifestAction>,
    /// Event hook entrypoints declared by the plugin.
    pub events: Vec<PluginManifestEvent>,
    /// Pane entrypoints declared by the plugin.
    pub panes: Vec<PluginManifestPane>,
    /// Link/route handlers declared by the plugin.
    pub links: Vec<PluginManifestLinkHandler>,
    /// Profiles declared by the plugin (`[[profiles]]`; the older
    /// `[[workspaces]]` key is read as an alias for one release).
    pub profiles: Vec<PluginManifestProfile>,
    /// Status-bar widgets contributed by the plugin.
    pub widgets: Vec<PluginManifestWidget>,
    /// Sidebar sections contributed by the plugin (`[[sidebar]]`).
    pub sidebar: Vec<PluginManifestSidebar>,
    /// Themes contributed by the plugin (`[[themes]]`).
    pub themes: Vec<PluginManifestTheme>,
    /// Long-running sidecars the server supervises (`[[startup]]`).
    #[serde(default)]
    pub startup: Vec<PluginManifestStartup>,
    /// In-app UI scripts a desktop client may run (`[ui]`).
    #[serde(default)]
    pub ui: Option<PluginManifestUi>,
}

/// The `[ui]` contract version this phux implements (`MAJOR.MINOR`). A
/// manifest's major must match; a newer minor loads, and anything it adds
/// is absent. 0.2 added `storage` and panels.
pub const UI_CONTRACT: &str = "0.2";

/// Every capability a `[ui]` table may request, in the order a prompt
/// lists them. Each one grants one service; nothing else reaches the
/// scripts.
pub const UI_CAPABILITIES: &[&str] = &["panes.read", "panes.focus", "actions.run", "storage"];

/// `[ui]`: scripts phux Rune's desktop app runs in a confined JavaScript
/// engine, with no file, network or process access, and only the
/// capabilities listed here once the person allows them.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestUi {
    /// The entry module, a `.js` file under the plugin root (relative,
    /// `/`-separated, never climbing out).
    pub entry: String,
    /// The contract the scripts were written against (`MAJOR.MINOR`).
    pub contract: String,
    /// Requested capabilities, each one of [`UI_CAPABILITIES`], without
    /// repeats, in [`UI_CAPABILITIES`] order.
    pub capabilities: Vec<String>,
}

/// Most `[[startup]]` entries one manifest may declare.
///
/// The server applies the same number again as a global cap across enabled
/// plugins, in `[[plugins]]` order. Validation enforces only the per-manifest
/// limit; entries past the global cap are skipped at start.
pub const MAX_STARTUP_ENTRIES: usize = 8;

/// One `[[startup]]` sidecar: a process the server keeps alive for the
/// plugin, not a hook and not a pane.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestStartup {
    /// Plugin-local startup id. Same character rules as an action id.
    pub id: String,
    /// Optional platform override. Combined with the manifest's top-level
    /// `platforms`: the entry runs only when both lists allow this OS. An
    /// omitted list allows every OS.
    pub platforms: Option<Vec<PluginPlatform>>,
    /// Command argv. A shell string is not accepted; the author writes
    /// `["sh", "-c", "..."]`.
    pub command: Vec<String>,
    /// Set when the entry is a `[[lua.scripts]]` event script. Its
    /// `command` is `phux lua script ...`, and the server runs it with its
    /// own `phux` binary rather than the one on `PATH`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lua: Option<PluginManifestLuaScript>,
}

/// One `[[lua.scripts]]` event script: a Lua file the server keeps running
/// as a `[[startup]]` sidecar, as rexd runs a `rex-plugin.toml` script.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestLuaScript {
    /// The script, an absolute path under the plugin root.
    pub path: PathBuf,
    /// What the script may reach (`[lua.capabilities]`).
    pub capabilities: PluginLuaCapabilities,
}

/// `[lua.capabilities]`: what a plugin's Lua may reach outside the Lua
/// state. Nothing by default; the script may always read its own plugin.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginLuaCapabilities {
    /// Programs `rex.exec` and new panes may start, by the name or path
    /// given as the first argument; `true` for any. Typing into a terminal
    /// also needs `true`.
    #[serde(default)]
    pub exec: PluginLuaGrant,
    /// Files and folders the Lua may read, `require`, or load; `true` for
    /// any. `~/` is the home folder; a relative path is under the plugin.
    #[serde(default)]
    pub read: PluginLuaGrant,
    /// Files and folders the Lua may write, create, remove, or rename;
    /// `true` for any.
    #[serde(default)]
    pub write: PluginLuaGrant,
    /// Other servers, through `rex.server`, and URLs, through
    /// `client.url.open`.
    #[serde(default)]
    pub network: bool,
}

/// `true` for every one, `false` or a list for only those.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(untagged)]
pub enum PluginLuaGrant {
    /// `true`: every one; `false`: none.
    Every(bool),
    /// Only these.
    Only(Vec<String>),
}

impl Default for PluginLuaGrant {
    fn default() -> Self {
        Self::Every(false)
    }
}

/// One `[[themes]]` entry: a catalog name and the directory, under the
/// plugin root, holding its `colors.toml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestTheme {
    /// Catalog name (`[a-z0-9_][a-z0-9._+-]*`).
    pub name: String,
    /// Absolute theme directory (the manifest's relative `path`, resolved).
    pub path: PathBuf,
}

/// Platform names accepted in plugin manifests.
#[derive(
    Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum PluginPlatform {
    /// Linux.
    Linux,
    /// macOS.
    Macos,
    /// Windows.
    Windows,
}

/// Whether a manifest platform list allows this machine. An omitted list allows every OS.
#[must_use]
pub fn platforms_allow(platforms: Option<&[PluginPlatform]>) -> bool {
    platforms.is_none_or(|platforms| {
        platforms.iter().any(|platform| match platform {
            PluginPlatform::Linux => cfg!(target_os = "linux"),
            PluginPlatform::Macos => cfg!(target_os = "macos"),
            PluginPlatform::Windows => cfg!(target_os = "windows"),
        })
    })
}

/// Build command declared in a plugin manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestBuild {
    /// Optional platform override for this build step.
    pub platforms: Option<Vec<PluginPlatform>>,
    /// Command argv to execute.
    pub command: Vec<String>,
}

/// Agent state declared in a plugin manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestAgent {
    /// Plugin-local agent id.
    pub id: String,
    /// Human-readable agent label.
    pub label: String,
    /// Optional human-readable description.
    pub description: Option<String>,
    /// Current state reported by this declarative surface.
    pub state: PluginAgentState,
    /// Attention level consumers may use for sorting or notification badges.
    pub attention: PluginAgentAttention,
    /// Context names where this agent is relevant.
    pub contexts: Vec<String>,
}

/// Normalized state labels for agent-aware consumers.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum PluginAgentState {
    /// State cannot be determined yet.
    #[default]
    Unknown,
    /// Agent is available and not actively working.
    Idle,
    /// Agent is currently doing work.
    Working,
    /// Agent is waiting for human input or otherwise blocked.
    Blocked,
}

/// Normalized attention priority for agent-aware consumers.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum PluginAgentAttention {
    /// Explicitly no attention requested.
    None,
    /// Low-priority background signal.
    Low,
    /// Normal attention priority.
    #[default]
    Normal,
    /// High-priority signal that should be surfaced prominently.
    High,
}

/// Action entrypoint declared in a plugin manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestAction {
    /// Plugin-local action id.
    pub id: String,
    /// Human-readable action title.
    pub title: String,
    /// Optional human-readable description.
    pub description: Option<String>,
    /// Context names where this action is relevant.
    pub contexts: Vec<String>,
    /// Optional platform override for this action.
    pub platforms: Option<Vec<PluginPlatform>>,
    /// Command argv to execute.
    pub command: Vec<String>,
    /// Optional prefix-table chord sequence (e.g. `"g s"`) merged into the
    /// TUI's prefix table; on any conflict the user's binding wins.
    #[serde(default)]
    pub keys: Option<String>,
    /// Portable modifier chord, independent of legacy prefix keys.
    #[serde(default)]
    pub shortcut: Option<String>,
    /// Explicit invocation transport; legacy when omitted.
    #[serde(default)]
    pub protocol: ActionProtocol,
    /// Requested stdio capabilities; actual support is negotiated in hello.
    #[serde(default)]
    pub capabilities: Vec<Capability>,
}

/// Event hook entrypoint declared in a plugin manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestEvent {
    /// Plugin-local event hook id.
    pub id: String,
    /// Human-readable event hook title.
    pub title: String,
    /// Optional human-readable description.
    pub description: Option<String>,
    /// Event name this hook observes.
    pub on: String,
    /// Optional platform override for this hook.
    pub platforms: Option<Vec<PluginPlatform>>,
    /// Command argv to execute.
    pub command: Vec<String>,
}

/// Pane entrypoint declared in a plugin manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestPane {
    /// Plugin-local pane id.
    pub id: String,
    /// Human-readable pane title.
    pub title: String,
    /// Optional human-readable description.
    pub description: Option<String>,
    /// Optional platform override for this pane.
    pub platforms: Option<Vec<PluginPlatform>>,
    /// Where the TUI places the pane.
    pub placement: PluginPanePlacement,
    /// Command argv to execute.
    pub command: Vec<String>,
}

/// Link or route handler declared in a plugin manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestLinkHandler {
    /// Plugin-local link handler id.
    pub id: String,
    /// Human-readable link handler title.
    pub title: String,
    /// Optional human-readable description.
    pub description: Option<String>,
    /// Context names where this handler is relevant.
    pub contexts: Vec<String>,
    /// URI schemes this handler accepts.
    pub schemes: Vec<String>,
    /// Whole-link globs this handler accepts; `*` matches any run.
    pub patterns: Vec<String>,
    /// Optional platform override for this handler.
    pub platforms: Option<Vec<PluginPlatform>>,
    /// Where the command runs.
    #[serde(default)]
    pub run_on: PluginLinkRunOn,
    /// Command argv to execute.
    pub command: Vec<String>,
}

/// Where a link handler's command runs.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum PluginLinkRunOn {
    /// On the machine that clicked, with the pane's host as context.
    #[default]
    Client,
    /// In a split beside the pane, on the machine that runs it.
    PaneHost,
}

/// Composition profile declared in a plugin manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestProfile {
    /// Plugin-local profile id.
    pub id: String,
    /// Human-readable profile title.
    pub title: String,
    /// Optional human-readable description.
    pub description: Option<String>,
    /// Context names where this profile is relevant.
    pub contexts: Vec<String>,
    /// Agent ids this profile composes.
    pub agents: Vec<String>,
    /// Action ids this profile surfaces.
    pub actions: Vec<String>,
    /// Event ids this profile subscribes to.
    pub events: Vec<String>,
    /// Pane roles this profile wants phux to create or restore.
    pub panes: Vec<PluginProfilePane>,
}

/// Pane role inside a plugin profile profile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginProfilePane {
    /// Plugin-local profile pane role id.
    pub id: String,
    /// Referenced [`PluginManifestPane::id`].
    pub pane: String,
    /// Role label used by composition tools.
    pub role: String,
    /// Optional human-readable description.
    pub description: Option<String>,
}

/// Status-bar widget contributed by a plugin (`[[widgets]]`): a widget spec
/// plus a plugin-local `id` and the `slot` it appends to, after the user's
/// own widgets.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PluginManifestWidget {
    /// Plugin-local widget id.
    pub id: String,
    /// Which status-bar slot the widget appends to.
    pub slot: PluginWidgetSlot,
    /// Widget kind (`exec`, `text`, ... — any registered kind).
    pub kind: String,
    /// Kind-specific options, exactly as a `[status]` widget table would
    /// carry them.
    pub opts: std::collections::BTreeMap<String, toml::Value>,
}

/// Status-bar slot a plugin widget appends to.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum PluginWidgetSlot {
    /// Append to the left slot.
    Left,
    /// Append to the center slot.
    Center,
    /// Append to the right slot (the conventional home for indicators).
    #[default]
    Right,
}

/// Sidebar section contributed by a plugin (`[[sidebar]]`).
///
/// A titled, fixed-height panel whose rows are this session's panes, each
/// rendered from `format`. A pane contributes a row only when every token
/// `format` names resolves for it (see [`crate::vocab::SIDEBAR_TOKENS`]).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestSidebar {
    /// Plugin-local section id.
    pub id: String,
    /// Section header text.
    pub title: String,
    /// Row template; `{token}` occurrences are replaced per pane.
    pub format: String,
    /// Rows the section reserves under its header, whatever its population.
    pub rows: u8,
}

/// Default [`PluginManifestSidebar::rows`].
pub const SIDEBAR_SECTION_DEFAULT_ROWS: u8 = 3;
/// Largest accepted [`PluginManifestSidebar::rows`].
pub const SIDEBAR_SECTION_MAX_ROWS: u8 = 8;

/// Placement requested by a plugin pane entrypoint.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum PluginPanePlacement {
    /// Floating box over the pane area, in no window; closes when its
    /// process exits or the user dismisses it.
    #[default]
    Overlay,
    /// Split next to the focused pane.
    Split,
    /// New window/tab.
    Tab,
    /// Zoomed pane view.
    Zoomed,
}

/// Where `phux plugin install` puts plugins.
///
/// `$XDG_DATA_HOME/phux/plugins`, else `~/.local/share/phux/plugins`;
/// `None` with neither set. A plugin anywhere else was linked
/// (`phux plugin link`) from a folder of its own.
#[must_use]
pub fn installed_dir() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
        && !xdg.is_empty()
    {
        return Some(PathBuf::from(xdg).join("phux").join("plugins"));
    }
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("phux")
            .join("plugins"),
    )
}

/// Resolve a configured manifest path against the config file's directory.
#[must_use]
pub fn resolve_manifest_path(manifest: &Path, config_path: &Path) -> PathBuf {
    if manifest.is_absolute() {
        return manifest.to_path_buf();
    }
    config_path
        .parent()
        .map_or_else(|| manifest.to_path_buf(), |parent| parent.join(manifest))
}

/// Load the manifests of every enabled plugin in `entries`.
///
/// Best-effort: a manifest that fails to load is skipped with a warning, so
/// one broken plugin cannot take down the consumer. Use
/// [`load_plugin_manifest`] for per-manifest errors.
#[must_use]
pub fn load_enabled_manifests(
    config_path: &Path,
    entries: &[PluginConfigEntry],
) -> Vec<PluginManifest> {
    let mut manifests = Vec::new();
    for entry in entries {
        if !entry.enabled {
            continue;
        }
        let manifest_path = resolve_manifest_path(&entry.manifest, config_path);
        match load_plugin_manifest(&manifest_path) {
            Ok(manifest) => manifests.push(manifest),
            Err(err) => {
                tracing::warn!(
                    manifest = %manifest_path.display(),
                    error = %err,
                    "skipping plugin manifest that failed to load",
                );
            }
        }
    }
    manifests
}

/// Error raised while reading or validating a plugin manifest.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PluginManifestError {
    /// I/O failure while reading the manifest.
    #[error("plugin manifest io: {0}")]
    Io(#[from] std::io::Error),
    /// TOML parse failure.
    #[error("{}: {message}", path.display())]
    Parse {
        /// Manifest path.
        path: PathBuf,
        /// Parse message.
        message: String,
    },
    /// Schema validation failure after TOML parsing.
    #[error("{0}")]
    Invalid(String),
}

const fn default_true() -> bool {
    true
}
