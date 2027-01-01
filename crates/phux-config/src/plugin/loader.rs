use std::path::{Path, PathBuf};

use serde::Deserialize;

mod source;
use source::load_manifest_source;

use super::profile::{ProfileSourceSlices, RawPluginManifestProfile, normalize_profiles};
use super::validate::{
    non_empty, normalize_command, normalize_id, reject_duplicate_ids, trim_optional,
};
use super::{
    MAX_STARTUP_ENTRIES, PluginAgentAttention, PluginAgentState, PluginLinkRunOn, PluginManifest,
    PluginManifestAction, PluginManifestAgent, PluginManifestBuild, PluginManifestError,
    PluginManifestEvent, PluginManifestLinkHandler, PluginManifestPane, PluginManifestSidebar,
    PluginManifestStartup, PluginManifestTheme, PluginManifestWidget, PluginPanePlacement,
    PluginPlatform, PluginWidgetSlot, SIDEBAR_SECTION_DEFAULT_ROWS, SIDEBAR_SECTION_MAX_ROWS,
};

/// A `phux-plugin.toml` as written: what `load_plugin_manifest` validates.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RawPluginManifest {
    id: String,
    name: String,
    version: String,
    min_phux_version: String,
    /// The newest form this manifest has parts for: `1`, the default, or a
    /// newer one, whose parts an older phux leaves out instead of refusing
    /// the plugin.
    #[serde(default, rename = "manifest")]
    #[schemars(range(min = 1))]
    _manifest: Option<u32>,
    /// The Lua API revision the plugin's Lua was written for, as Rex's
    /// `rex_api`. phux refuses a plugin that needs a newer one.
    #[serde(default)]
    #[schemars(range(min = 1))]
    rex_api: Option<u32>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    platforms: Option<Vec<PluginPlatform>>,
    #[serde(default)]
    build: Vec<RawPluginManifestBuild>,
    #[serde(default)]
    agents: Vec<RawPluginManifestAgent>,
    #[serde(default)]
    actions: Vec<RawPluginManifestAction>,
    #[serde(default)]
    events: Vec<RawPluginManifestEvent>,
    #[serde(default)]
    panes: Vec<RawPluginManifestPane>,
    #[serde(default)]
    links: Vec<RawPluginManifestLinkHandler>,
    /// `[[profiles]]`; `[[workspaces]]` is its spelling before the word
    /// "workspace" meant linked sessions, read for one release.
    #[serde(default, alias = "workspaces")]
    profiles: Vec<RawPluginManifestProfile>,
    #[serde(default)]
    widgets: Vec<RawPluginManifestWidget>,
    #[serde(default)]
    sidebar: Vec<RawPluginManifestSidebar>,
    #[serde(default)]
    themes: Vec<RawPluginManifestTheme>,
    #[serde(default)]
    startup: Vec<RawPluginManifestStartup>,
    /// Programs that make tiles. The server starts one when a tile of it is
    /// asked for.
    #[serde(default)]
    creators: Vec<super::creators::RawPluginManifestCreator>,
    /// Programs that read the conversations of agents. The server starts one
    /// while someone looks at a conversation.
    #[serde(default)]
    talks: Vec<super::talks::RawPluginManifestTalk>,
    /// In-app UI for the desktop app: scripts in a confined engine
    /// with only the capabilities listed.
    #[serde(default)]
    ui: Option<RawPluginManifestUi>,
    /// Lua event scripts the server keeps running (`[[lua.scripts]]`), and
    /// what they may reach (`[lua.capabilities]`).
    #[serde(default)]
    lua: Option<super::lua::RawPluginManifestLua>,
}

/// `[ui]` as written.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestUi {
    /// The entry module: a `.js` file under the plugin root.
    entry: String,
    /// The contract version the scripts target (`MAJOR.MINOR`, such as `"0.1"`).
    contract: String,
    /// What the scripts may use: `panes.read`, `panes.focus`, `actions.run`,
    /// `storage`.
    #[serde(default)]
    capabilities: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestStartup {
    id: String,
    #[serde(default)]
    platforms: Option<Vec<PluginPlatform>>,
    command: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestTheme {
    name: String,
    path: PathBuf,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestSidebar {
    id: String,
    title: String,
    format: String,
    #[serde(default)]
    rows: Option<u8>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestBuild {
    #[serde(default)]
    platforms: Option<Vec<PluginPlatform>>,
    command: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestAgent {
    id: String,
    label: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    state: PluginAgentState,
    #[serde(default)]
    attention: PluginAgentAttention,
    #[serde(default)]
    contexts: Vec<String>,
}

include!("loader_action.rs");

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestEvent {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    on: String,
    #[serde(default)]
    platforms: Option<Vec<PluginPlatform>>,
    command: Vec<String>,
}

/// Raw `[[widgets]]` entry. No `deny_unknown_fields`: every key besides
/// `id` / `slot` / `kind` is a kind-specific widget option captured by the
/// flattened `opts` map (the same open shape `[status]` widget tables use).
#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct RawPluginManifestWidget {
    id: String,
    #[serde(default)]
    slot: PluginWidgetSlot,
    kind: String,
    #[serde(flatten)]
    #[schemars(with = "std::collections::BTreeMap<String, serde_json::Value>")]
    opts: std::collections::BTreeMap<String, toml::Value>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestPane {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    platforms: Option<Vec<PluginPlatform>>,
    #[serde(default)]
    placement: PluginPanePlacement,
    command: Vec<String>,
}

/// Load and validate a `phux-plugin.toml` manifest.
///
/// # Errors
///
/// Returns an error if the file cannot be read, cannot be parsed as TOML,
/// or violates the plugin manifest schema.
pub fn load_plugin_manifest(path: &Path) -> Result<PluginManifest, PluginManifestError> {
    let source = load_manifest_source(path)?;
    let manifest_path = source.canonical_path;
    let plugin_root = manifest_path
        .parent()
        .ok_or_else(|| PluginManifestError::Invalid("manifest path has no parent".to_owned()))?
        .to_path_buf();
    let (raw, skipped) =
        super::newer::read(&source.input).map_err(|err| PluginManifestError::Parse {
            path: source.display_path,
            message: err.message().to_owned(),
        })?;

    let id = normalize_id(&raw.id, true, "plugin id")?;
    let name = non_empty(&raw.name, "plugin name")?;
    let version = non_empty(&raw.version, "plugin version")?;
    let min_phux_version = non_empty(&raw.min_phux_version, "plugin min_phux_version")?;
    super::version::enforce_min_phux_version(
        &id,
        &min_phux_version,
        super::version::CURRENT_PHUX_VERSION,
    )?;
    if let Some(rex_api) = raw.rex_api {
        super::version::enforce_rex_api(
            &id,
            rex_api,
            super::version::OLDEST_REX_API,
            super::version::CURRENT_REX_API,
        )?;
    }

    // Workspaces resolve references into the sections before them.
    let build = raw
        .build
        .into_iter()
        .map(normalize_build)
        .collect::<Result<Vec<_>, _>>()?;
    let agents =
        normalize_unique_section(raw.agents, normalize_agent, id_of_agent, "plugin agent")?;
    let actions =
        normalize_unique_section(raw.actions, normalize_action, id_of_action, "plugin action")?;
    let events =
        normalize_unique_section(raw.events, normalize_event, id_of_event, "plugin event")?;
    let panes = normalize_unique_section(raw.panes, normalize_pane, id_of_pane, "plugin pane")?;
    let links = normalize_unique_section(
        raw.links,
        normalize_link_handler,
        id_of_link,
        "plugin link handler",
    )?;
    let profiles = normalize_profiles(
        raw.profiles,
        ProfileSourceSlices {
            agents: &agents,
            actions: &actions,
            events: &events,
            panes: &panes,
        },
    )?;
    let widgets =
        normalize_unique_section(raw.widgets, normalize_widget, id_of_widget, "plugin widget")?;
    let sidebar = normalize_unique_section(
        raw.sidebar,
        normalize_sidebar,
        id_of_sidebar,
        "plugin sidebar section",
    )?;
    let themes = normalize_themes(&raw.themes, &plugin_root)?;
    let startup = normalize_startup_section(raw.startup, raw.lua, &plugin_root, &id)?;
    let creators = super::creators::normalize(raw.creators)?;
    let talks = super::talks::normalize(raw.talks)?;
    let ui = raw
        .ui
        .map(|ui| super::ui::normalize_ui(&ui.entry, &ui.contract, &ui.capabilities, &plugin_root))
        .transpose()?;

    Ok(PluginManifest {
        id,
        name,
        version,
        min_phux_version,
        description: raw.description.as_deref().and_then(trim_optional),
        manifest_path,
        plugin_root,
        platforms: raw.platforms,
        build,
        agents,
        actions,
        events,
        panes,
        links,
        profiles,
        widgets,
        sidebar,
        themes,
        startup,
        creators,
        talks,
        ui,
        skipped,
    })
}

fn normalize_themes(
    raw: &[RawPluginManifestTheme],
    plugin_root: &Path,
) -> Result<Vec<PluginManifestTheme>, PluginManifestError> {
    let themes = raw.iter().map(|theme| normalize_theme(theme, plugin_root));
    let themes = themes.collect::<Result<Vec<_>, _>>()?;
    let names = themes.iter().map(|theme| theme.name.as_str());
    reject_duplicate_ids(names, "plugin theme")?;
    Ok(themes)
}

/// Validate one `[[themes]]` entry: a usable catalog name and a relative
/// directory under the plugin root that holds a `colors.toml`. The file is
/// not parsed here; a broken palette is the theme loader's finding.
fn normalize_theme(
    raw: &RawPluginManifestTheme,
    plugin_root: &Path,
) -> Result<PluginManifestTheme, PluginManifestError> {
    let name = raw.name.trim().to_owned();
    if !crate::theme::is_valid_name(&name) {
        return Err(PluginManifestError::Invalid(format!(
            "plugin theme name {} must match [a-z0-9_][a-z0-9._+-]*",
            phux_protocol::text::quoted(&raw.name)
        )));
    }
    if raw.path.is_absolute()
        || raw
            .path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(PluginManifestError::Invalid(format!(
            "plugin theme '{name}': path must be relative to the plugin root and not climb out of it"
        )));
    }
    let path = plugin_root.join(&raw.path);
    if !path.join(crate::theme::COLORS_FILE).is_file() {
        return Err(PluginManifestError::Invalid(format!(
            "plugin theme '{name}': {} has no {}",
            path.display(),
            crate::theme::COLORS_FILE
        )));
    }
    Ok(PluginManifestTheme { name, path })
}

/// Normalize one repeated section entry by entry, then reject duplicate
/// ids within it. `label` names the section in both error paths.
fn normalize_unique_section<R, T>(
    raw: Vec<R>,
    normalize: fn(R) -> Result<T, PluginManifestError>,
    id_of: fn(&T) -> &str,
    label: &str,
) -> Result<Vec<T>, PluginManifestError> {
    let entries = raw
        .into_iter()
        .map(normalize)
        .collect::<Result<Vec<_>, _>>()?;
    reject_duplicate_ids(entries.iter().map(id_of), label)?;
    Ok(entries)
}

const fn id_of_agent(agent: &PluginManifestAgent) -> &str {
    agent.id.as_str()
}

const fn id_of_action(action: &PluginManifestAction) -> &str {
    action.id.as_str()
}

const fn id_of_event(event: &PluginManifestEvent) -> &str {
    event.id.as_str()
}

const fn id_of_pane(pane: &PluginManifestPane) -> &str {
    pane.id.as_str()
}

const fn id_of_link(link: &PluginManifestLinkHandler) -> &str {
    link.id.as_str()
}

const fn id_of_widget(widget: &PluginManifestWidget) -> &str {
    widget.id.as_str()
}

const fn id_of_sidebar(section: &PluginManifestSidebar) -> &str {
    section.id.as_str()
}

const fn id_of_startup(entry: &PluginManifestStartup) -> &str {
    entry.id.as_str()
}

/// Every `[[startup]]` entry, then one per `[[lua.scripts]]` entry, with
/// unique ids and at most [`MAX_STARTUP_ENTRIES`] of them.
fn normalize_startup_section(
    raw: Vec<RawPluginManifestStartup>,
    lua: Option<super::lua::RawPluginManifestLua>,
    plugin_root: &Path,
    id: &str,
) -> Result<Vec<PluginManifestStartup>, PluginManifestError> {
    let mut startup = raw
        .into_iter()
        .map(normalize_startup)
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(lua) = lua {
        startup.extend(super::lua::startup_entries(lua, plugin_root)?);
    }
    reject_duplicate_ids(startup.iter().map(id_of_startup), "plugin startup")?;
    if startup.len() > MAX_STARTUP_ENTRIES {
        return Err(PluginManifestError::Invalid(format!(
            "plugin {id} declares {} [[startup]] and [[lua.scripts]] entries; at most {MAX_STARTUP_ENTRIES} are allowed",
            startup.len()
        )));
    }
    Ok(startup)
}

fn normalize_startup(
    raw: RawPluginManifestStartup,
) -> Result<PluginManifestStartup, PluginManifestError> {
    Ok(PluginManifestStartup {
        id: normalize_id(&raw.id, false, "plugin startup id")?,
        platforms: raw.platforms,
        command: normalize_command(&raw.command)?,
        lua: None,
    })
}

/// Validate one `[[sidebar]]` section: every `{token}` its `format` names is
/// in [`crate::vocab::SIDEBAR_TOKENS`] (with a did-you-mean on a typo), and
/// `rows` is within `1..=SIDEBAR_SECTION_MAX_ROWS`.
fn normalize_sidebar(
    raw: RawPluginManifestSidebar,
) -> Result<PluginManifestSidebar, PluginManifestError> {
    let RawPluginManifestSidebar {
        id,
        title,
        format,
        rows,
    } = raw;
    let id = normalize_id(&id, false, "plugin sidebar section id")?;
    let format = non_empty(&format, "plugin sidebar section format")?;
    if let Some((token, suggestion)) = crate::vocab::unknown_sidebar_token(&format) {
        let hint = suggestion.map_or_else(
            || format!(" (known: {})", crate::vocab::SIDEBAR_TOKENS.join(", ")),
            |near| format!(" (did you mean `{{{near}}}`?)"),
        );
        return Err(PluginManifestError::Invalid(format!(
            "plugin sidebar section '{id}': unknown format token `{{{token}}}`{hint}"
        )));
    }
    let rows = rows.unwrap_or(SIDEBAR_SECTION_DEFAULT_ROWS);
    if !(1..=SIDEBAR_SECTION_MAX_ROWS).contains(&rows) {
        return Err(PluginManifestError::Invalid(format!(
            "plugin sidebar section '{id}': rows must be 1..={SIDEBAR_SECTION_MAX_ROWS}, got {rows}"
        )));
    }
    Ok(PluginManifestSidebar {
        title: non_empty(&title, "plugin sidebar section title")?,
        id,
        format,
        rows,
    })
}

fn normalize_widget(
    raw: RawPluginManifestWidget,
) -> Result<PluginManifestWidget, PluginManifestError> {
    Ok(PluginManifestWidget {
        id: normalize_id(&raw.id, false, "plugin widget id")?,
        slot: raw.slot,
        kind: non_empty(&raw.kind, "plugin widget kind")?,
        opts: raw.opts,
    })
}

fn normalize_build(
    raw: RawPluginManifestBuild,
) -> Result<PluginManifestBuild, PluginManifestError> {
    let command = normalize_command(&raw.command)?;

    Ok(PluginManifestBuild {
        platforms: raw.platforms,
        command,
    })
}

fn normalize_agent(
    raw: RawPluginManifestAgent,
) -> Result<PluginManifestAgent, PluginManifestError> {
    let contexts = raw
        .contexts
        .into_iter()
        .map(|context| non_empty(&context, "plugin agent context"))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(PluginManifestAgent {
        id: normalize_id(&raw.id, false, "plugin agent id")?,
        label: non_empty(&raw.label, "plugin agent label")?,
        description: raw.description.as_deref().and_then(trim_optional),
        state: raw.state,
        attention: raw.attention,
        contexts,
    })
}

fn normalize_event(
    raw: RawPluginManifestEvent,
) -> Result<PluginManifestEvent, PluginManifestError> {
    let command = normalize_command(&raw.command)?;

    Ok(PluginManifestEvent {
        id: normalize_id(&raw.id, false, "plugin event id")?,
        title: non_empty(&raw.title, "plugin event title")?,
        description: raw.description.as_deref().and_then(trim_optional),
        on: non_empty(&raw.on, "plugin event name")?,
        platforms: raw.platforms,
        command,
    })
}

fn normalize_pane(raw: RawPluginManifestPane) -> Result<PluginManifestPane, PluginManifestError> {
    let command = normalize_command(&raw.command)?;

    Ok(PluginManifestPane {
        id: normalize_id(&raw.id, false, "plugin pane id")?,
        title: non_empty(&raw.title, "plugin pane title")?,
        description: raw.description.as_deref().and_then(trim_optional),
        platforms: raw.platforms,
        placement: raw.placement,
        command,
    })
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestLinkHandler {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    contexts: Vec<String>,
    #[serde(default)]
    schemes: Vec<String>,
    #[serde(default)]
    patterns: Vec<String>,
    #[serde(default)]
    platforms: Option<Vec<PluginPlatform>>,
    #[serde(default)]
    run_on: PluginLinkRunOn,
    command: Vec<String>,
}

fn normalize_link_handler(
    raw: RawPluginManifestLinkHandler,
) -> Result<PluginManifestLinkHandler, PluginManifestError> {
    let contexts = raw
        .contexts
        .iter()
        .map(|context| non_empty(context, "plugin link handler context"))
        .collect::<Result<Vec<_>, _>>()?;
    let schemes = raw
        .schemes
        .iter()
        .map(|scheme| non_empty(scheme, "plugin link handler scheme"))
        .collect::<Result<Vec<_>, _>>()?;
    let patterns = raw
        .patterns
        .iter()
        .map(|pattern| non_empty(pattern, "plugin link handler pattern"))
        .collect::<Result<Vec<_>, _>>()?;
    if schemes.is_empty() && patterns.is_empty() {
        return Err(PluginManifestError::Invalid(
            "plugin link handler requires at least one scheme or pattern".to_owned(),
        ));
    }
    let command = normalize_command(&raw.command)?;

    Ok(PluginManifestLinkHandler {
        id: normalize_id(&raw.id, false, "plugin link handler id")?,
        title: non_empty(&raw.title, "plugin link handler title")?,
        description: raw.description.as_deref().and_then(trim_optional),
        contexts,
        schemes,
        patterns,
        platforms: raw.platforms,
        run_on: raw.run_on,
        command,
    })
}
