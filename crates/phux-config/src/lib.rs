//! phux-config: the typed `config.toml` schema (`docs/config.md`),
//! its layered loader, and the status-bar widget specs and validators.
//!
//! Parse errors carry `line:col` derived from the TOML span; errors on a
//! merged layer stack carry no position rather than a fabricated one.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(rustdoc::private_intra_doc_links)]

pub mod check;
pub mod connector;
pub mod distro;
pub mod document;
mod host_theme;
pub mod integration;
pub mod json_schema;
pub mod keybind;
pub mod loader;
pub mod machine_policy;
pub mod mirror;
pub mod onboarding;
pub mod open_url;
pub mod overlay;
pub mod plugin;
pub mod producer;
pub mod project;
pub mod satellite;
pub mod scaffold;
mod schema;
pub mod session_name;
pub mod settings;
pub mod shell;
pub mod tailnet;
pub mod tailnet_owner;
pub mod theme;
pub mod theme_slots;
pub mod toml_registry;
pub mod unused;
pub mod uplink;
pub mod vocab;
pub mod widget;

pub use check::{CheckReport, Fault, Finding, Severity};
pub use connector::ConnectorConfigEntry;
pub use mirror::MirrorConfigEntry;
/// Kept at its old path; the guard itself lives in `phux_config_core::guard`.
pub use phux_config_core::guard as production;
use phux_config_core::layer;
pub use phux_config_core::{
    ConfigError, ConfigProvenance, IconConfigEntry, KeyOrigin, LayerSource, LoadedConfigSource,
    MAX_EXTENDS_DEPTH, OrganizeCfg, RemoteConfigEntry, RuneCfg, SessionConfigEntry, UpdateCfg,
    build_name, byte_offset_to_line_col, host_color, instance, is_executable, known_authorities,
    labs, loaded_config_files, loaded_config_sources, pane_icon, remote, server_bundle,
    session_color, socket,
};
pub use producer::ProducerConfigEntry;
pub use project::ProjectConfigEntry;
pub use satellite::SatelliteConfigEntry;
pub use schema::{
    Action, AuditCfg, AuditReads, ChromeCfg, ClipboardRead, ClipboardWrite, Config, CwdInheritance,
    DEFAULT_AGENT_LOG_BYTES, DEFAULT_APPROVAL_MAX_PENDING, DEFAULT_APPROVAL_MAX_PENDING_TOTAL,
    DEFAULT_APPROVAL_TTL_SECS, DEFAULT_EVENT_JOURNAL_BYTES, DEFAULT_EVENT_JOURNAL_ENTRIES,
    DEFAULT_HISTORY_BYTES, DEFAULT_METADATA_VALUE_BYTES, DEFAULT_RETAIN_ON_EXIT_MAX,
    DEFAULT_RETAIN_ON_EXIT_MAX_SECS, DEFAULT_RETAIN_ON_EXIT_SECS, DEFAULT_SHARE_BULK_DELETE_LIMIT,
    DEFAULT_SHARE_BULK_DELETE_WINDOW_SECS, DEFAULT_SHARE_BYTES, DEFAULT_SHARE_FILE_BYTES,
    DEFAULT_SHARE_TRASH_TTL_SECS, DEFAULT_SHARE_WRITE_RATE_BYTES,
    DEFAULT_SHARE_WRITE_RATE_WINDOW_SECS, DefaultsCfg, DeveloperCfg, ExperimentalCfg, ForwardCfg,
    FromPrograms, HookEntry, IrohCfg, JoinedAccess, KeepAwake, KeybindingsCfg, LabsCfg, LimitsCfg,
    MAX_AGENT_LOG_BYTES, MAX_APPROVAL_MAX_PENDING, MAX_APPROVAL_MAX_PENDING_TOTAL,
    MAX_APPROVAL_TTL_SECS, MAX_EVENT_JOURNAL_BYTES, MAX_EVENT_JOURNAL_ENTRIES, MAX_HISTORY_BYTES,
    MAX_RETAIN_ON_EXIT_MAX, ModeOptions, NotificationsCfg, NotifyMode, NotifyProtocol, ParamAction,
    PolicyCfg, PolicyMode, RESUME_TOKEN_PLACEHOLDER, RestoreCfg, RestoreProgram, RestoreTrust,
    SHARE_CONFIG_STAMP_MAX_BYTES, ScrollbackLimits, ShareCfg, ShareEntry, SidebarCfg,
    SidebarPosition, StatusCfg, StatusPosition, ThemeCfg, VoiceCfg, Widget, WidgetSpec, WindowSize,
    resolve_share_root, valid_share_name,
};
pub use session_name::{
    DEFAULT_SESSION_NAME, FirstSession, NameRng, RANDOM_NAME_PLACEHOLDER, random_name,
    render_default_session_name, render_session_name_template_with, template_has_random_name,
};
pub use settings::{
    Applies, CATALOG, Edit, EditOutcome, SettingKind, SettingSection, SettingSpec, SettingsSnapshot,
};
pub use uplink::{UplinkConfigEntry, UplinkLink};
pub use widget::{CellStyle, WidgetError};

use std::path::{Path, PathBuf};

/// `$XDG_DATA_HOME/phux`, falling back to `$HOME/.local/share/phux`.
/// Empty values count as unset.
#[must_use]
pub fn data_root() -> Option<PathBuf> {
    let dir = |key: &str| {
        std::env::var_os(key)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let base = dir("XDG_DATA_HOME")
        .or_else(|| dir("HOME").map(|home| home.join(".local").join("share")))?;
    Some(base.join("phux"))
}

/// The shipped default config, embedded at compile time. The loader layers
/// the user's file over it; [`parse_str`] alone does not. It is one TOML
/// document kept in `default/` as sections, joined in order.
///
/// ```
/// let cfg = phux_config::parse_str(
///     phux_config::DEFAULT_CONFIG_TOML,
///     std::path::Path::new("default.toml"),
/// ).expect("embedded defaults must parse");
/// assert_eq!(cfg.keybindings.prefix, "C-a");
/// ```
pub const DEFAULT_CONFIG_TOML: &str = concat!(
    include_str!("default/defaults.toml"),
    include_str!("default/keybindings.toml"),
    include_str!("default/plugins-and-hosts.toml"),
    include_str!("default/status-and-chrome.toml"),
    include_str!("default/policy.toml"),
);

/// Parse one TOML config string, without the shipped defaults. `path` is
/// used only for error reporting.
///
/// # Errors
///
/// [`ConfigError::Parse`] for invalid TOML or a schema mismatch (unknown
/// fields are rejected).
pub fn parse_str(input: &str, path: &Path) -> Result<Config, ConfigError> {
    toml::from_str::<Config>(input)
        .map_err(|e| ConfigError::parse(path, input, e.span(), e.message()))
}

/// Parse `user_input` over [`DEFAULT_CONFIG_TOML`] and any `extends` layers.
///
/// Every leaf a later layer sets wins and tables merge recursively. Arrays
/// replace, unless the key is spelled `x-append`, which appends to the
/// inherited `x`. `path` also anchors relative `extends` entries, which are
/// read from disk.
///
/// # Errors
///
/// [`ConfigError::Parse`] for a parse or schema failure in any layer;
/// [`ConfigError::LayerRead`], [`ConfigError::LayerCycle`], or
/// [`ConfigError::Layer`] for layer-resolution failures.
pub fn parse_with_defaults(user_input: &str, path: &Path) -> Result<Config, ConfigError> {
    // With no overrides the shipped document is already settled. Attach reads
    // it for prediction, mouse capture and chrome without needing a source map.
    if user_input.is_empty() {
        return parse_str(DEFAULT_CONFIG_TOML, path);
    }
    parse_with_provenance(user_input, path).map(|(config, _)| config)
}

/// Parse the config and attribute its keys from the same read of each layer.
///
/// # Errors
///
/// As [`parse_with_defaults`].
pub fn parse_with_provenance(
    user_input: &str,
    path: &Path,
) -> Result<(Config, ConfigProvenance), ConfigError> {
    let layers = layer::merged_layers(DEFAULT_CONFIG_TOML, user_input, path)?;
    parse_layers(layers, user_input, path)
}

/// Deserialize an already-merged layer table into a [`Config`].
pub(crate) fn deserialize_merged(
    merged: toml::Table,
    user_input: &str,
    path: &Path,
) -> Result<Config, ConfigError> {
    serde_path_to_error::deserialize(toml::Value::Table(merged)).map_err(
        |err: serde_path_to_error::Error<toml::de::Error>| {
            // A merged stack has no span, so the key is the only "where".
            let key = err.path().to_string();
            let inner = err.inner();
            let message = phux_config_core::plain_message(inner.message());
            let message = if key == "." {
                message
            } else {
                format!("{key}: {message}")
            };
            ConfigError::parse(path, user_input, inner.span(), message)
        },
    )
}

/// The merged layer stack as a TOML table, without deserializing: what
/// `phux config show` renders. See [`merged_config_with_provenance`] for the
/// per-key attribution.
///
/// # Errors
///
/// As [`parse_with_defaults`], minus schema failures.
pub fn merged_config_table(user_input: &str, path: &Path) -> Result<toml::Table, ConfigError> {
    merged_config_with_provenance(user_input, path).map(|(table, _)| table)
}

/// Merge [`DEFAULT_CONFIG_TOML`], the `extends` layers and `user_input`, and
/// record which layer set each leaf.
///
/// Binding tables are settled: the newest spelling of a key wins and
/// `"none"` unbinds it. `path` anchors relative `extends` entries; with no
/// `extends`, no I/O occurs.
///
/// # Errors
///
/// As [`parse_with_defaults`], minus schema failures.
pub fn merged_config_with_provenance(
    user_input: &str,
    path: &Path,
) -> Result<(toml::Table, ConfigProvenance), ConfigError> {
    let (mut merged, mut provenance) = layer::merged_layers(DEFAULT_CONFIG_TOML, user_input, path)?;
    keybind::settle_bindings(&mut merged, &mut provenance);
    Ok((merged, provenance))
}

/// [`parse_with_defaults`] that also caps each `extends` file.
///
/// A layer that is not a regular file, or that yields more than
/// `max_file_bytes`, is unreadable. The root text is the string already read.
///
/// # Errors
///
/// As [`parse_with_defaults`], plus that per-file cap.
pub fn parse_with_defaults_file_cap(
    user_input: &str,
    path: &Path,
    max_file_bytes: u64,
) -> Result<Config, ConfigError> {
    let layers = layer::merged_with_budget(
        DEFAULT_CONFIG_TOML,
        user_input,
        path,
        None,
        Some(max_file_bytes),
    )?;
    parse_layers(layers, user_input, path).map(|(config, _)| config)
}

/// Keep the unbound keys so a plugin cannot rebind a key the user removed.
fn parse_layers(
    (mut merged, mut provenance): (toml::Table, ConfigProvenance),
    user_input: &str,
    path: &Path,
) -> Result<(Config, ConfigProvenance), ConfigError> {
    let unbound = keybind::settle_all(&mut merged, &mut provenance);
    let mut config = deserialize_merged(merged, user_input, path)?;
    config.keybindings.unbound = unbound.prefix;
    config.keybindings.unbound_direct = unbound.direct;
    Ok((config, provenance))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use phux_config_core::{ClientConfig, loader::parse_client};

    #[test]
    fn client_view_ignores_invalid_tui_schema_but_full_loader_still_rejects_it() {
        let path = Path::new("config.toml");
        let input = "[keybindings]\nprefix = 42\n";
        assert_eq!(
            parse_client(input, path).expect("client does not read keybindings"),
            ClientConfig::default()
        );
        assert!(super::parse_with_defaults(input, path).is_err());
    }

    #[test]
    fn embedded_defaults_need_no_layer_or_binding_resolution() -> Result<(), super::ConfigError> {
        let path = Path::new("default.toml");
        let (merged, _) = super::parse_with_provenance("", path)?;
        assert_eq!(super::parse_with_defaults("", path)?, merged);
        Ok(())
    }

    /// `phux-config-core`'s client view starts from an empty stack, which is
    /// right only while the shipped defaults set none of its tables.
    #[test]
    fn shipped_defaults_set_nothing_the_client_view_reads() {
        let path = Path::new("default.toml");
        assert_eq!(
            parse_client(super::DEFAULT_CONFIG_TOML, path).expect("defaults parse"),
            ClientConfig::default()
        );
        let full = super::parse_with_defaults("", path).expect("defaults load");
        assert_eq!(full.remote, ClientConfig::default().remote);
        assert_eq!(full.organize, ClientConfig::default().organize);
        assert_eq!(full.sessions, ClientConfig::default().sessions);
    }
}
