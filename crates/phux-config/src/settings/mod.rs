//! The settings editor's model; edits round-trip through the user's
//! `config.toml`:
//!
//! 1. [`CATALOG`]: one [`SettingSpec`] per scalar schema key (composite keys
//!    are composition, not knobs). A test pins it to the schema both ways.
//! 2. [`SettingsSnapshot`]: the resolved layer stack, answering each key's
//!    effective value, shipped default, and origin layer.
//! 3. [`parse_input`]: the text a person writes for a value.
//! 4. The writer ([`apply_edit`] / [`write_edit`] / [`write_edits`]).

mod input;
mod write;

use std::path::Path;

pub use input::parse_input;
pub use write::{Edit, EditOutcome, apply_edit, write_edit, write_edits};

use crate::{
    ConfigError, ConfigProvenance, LayerSource, MAX_AGENT_LOG_BYTES, MAX_EVENT_JOURNAL_BYTES,
    MAX_EVENT_JOURNAL_ENTRIES, MAX_HISTORY_BYTES, MAX_RETAIN_ON_EXIT_MAX,
};

/// A top-level `config.toml` table an editor shows. `Theme` has no
/// [`CATALOG`] rows; its free-form slots are read via
/// [`SettingsSnapshot::value_at`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingSection {
    /// `[defaults]`.
    Defaults,
    /// `[keybindings]`.
    Keybindings,
    /// `[status]`.
    Status,
    /// `[sidebar]`.
    Sidebar,
    /// `[chrome]`.
    Chrome,
    /// `[notifications]`.
    Notifications,
    /// `[theme]`.
    Theme,
    /// `[rune]`: the keys that the 2.0 desktop app reads.
    Rune,
    /// `[developer]`.
    Developer,
    /// `[labs]`: available independently of `developer.mode`.
    Labs,
    /// `[voice]`.
    Voice,
    /// `[organize]`.
    Organize,
    /// `[update]`.
    Update,
    /// `[limits]`.
    Limits,
}

impl SettingSection {
    /// Every section, in display order.
    pub const ALL: &'static [Self] = &[
        Self::Defaults,
        Self::Keybindings,
        Self::Status,
        Self::Sidebar,
        Self::Chrome,
        Self::Notifications,
        Self::Theme,
        Self::Rune,
        Self::Voice,
        Self::Organize,
        Self::Update,
        Self::Limits,
        Self::Developer,
        Self::Labs,
    ];

    /// Human title for a section header.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Defaults => "Defaults",
            Self::Keybindings => "Keybindings",
            Self::Status => "Status bar",
            Self::Sidebar => "Sidebar",
            Self::Chrome => "Chrome",
            Self::Notifications => "Notifications",
            Self::Theme => "Theme",
            Self::Rune => "Desktop app",
            Self::Developer => "Developer",
            Self::Labs => "Labs",
            Self::Voice => "Voice",
            Self::Organize => "Organize",
            Self::Update => "Update",
            Self::Limits => "Limits",
        }
    }

    /// The section's settings: its [`CATALOG`] rows, or the theme's slots.
    pub fn specs(self) -> impl Iterator<Item = &'static SettingSpec> {
        CATALOG
            .iter()
            .chain(crate::theme_slots::SLOT_SPECS)
            .filter(move |spec| spec.section == self)
    }

    /// The TOML table name, as the user writes it between brackets.
    #[must_use]
    pub const fn table(self) -> &'static str {
        match self {
            Self::Defaults => "defaults",
            Self::Keybindings => "keybindings",
            Self::Status => "status",
            Self::Sidebar => "sidebar",
            Self::Chrome => "chrome",
            Self::Notifications => "notifications",
            Self::Theme => "theme",
            Self::Rune => "rune",
            Self::Developer => "developer",
            Self::Labs => "labs",
            Self::Voice => "voice",
            Self::Organize => "organize",
            Self::Update => "update",
            Self::Limits => "limits",
        }
    }
}

/// How a setting's value is shaped, for an editor choosing a control.
///
/// The `Optional*` kinds and [`Argv`](Self::Argv) may be unset (the consumer
/// applies its fallback); the others always have a shipped value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKind {
    /// `true` / `false`.
    Bool,
    /// An integer within `[min, max]`, both inclusive.
    Integer {
        /// Smallest accepted value.
        min: i64,
        /// Largest accepted value.
        max: i64,
    },
    /// Free text.
    Text,
    /// One of the schema enum's kebab-case variant names.
    Choice(&'static [&'static str]),
    /// Tri-state: unset, `true`, or `false`.
    OptionalBool,
    /// Unset, or free text.
    OptionalText,
    /// Unset, `true`, `false`, or the name or file of a sound.
    OptionalSound,
    /// Unset, or an integer within `[min, max]`.
    OptionalInteger {
        /// Smallest accepted value.
        min: i64,
        /// Largest accepted value.
        max: i64,
    },
    /// Unset, or one of these names, of which the first is what unset means.
    OptionalChoice(&'static [&'static str]),
    /// Unset, or a number within `[min, max]` that need not be whole.
    OptionalNumber {
        /// Smallest accepted value.
        min: u8,
        /// Largest accepted value.
        max: u8,
    },
    /// Unset, or an argv: an array of strings, one per word.
    Argv,
    /// A keybinding chord under the `crate::keybind` grammar, e.g. `C-a`.
    Chord,
    /// A theme color string; a label for editors, not validated here.
    Color,
}

impl SettingKind {
    /// Whether empty text or `unset` removes the key.
    #[must_use]
    pub const fn accepts_unset(self) -> bool {
        matches!(
            self,
            Self::OptionalBool
                | Self::OptionalInteger { .. }
                | Self::OptionalNumber { .. }
                | Self::OptionalText
                | Self::OptionalSound
                | Self::OptionalChoice(_)
                | Self::Argv
        )
    }

    const fn nonnegative(max: i64) -> Self {
        Self::Integer { min: 0, max }
    }
}

/// When a change to a setting takes effect (`docs/config.md#when-a-change-takes-effect`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Applies {
    /// On `reload-config` / `phux config reload`.
    LiveReload,
    /// Read once when a client attaches.
    NextAttach,
    /// Read once at server start.
    NextSpawn,
}

/// One scalar setting of the schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingSpec {
    /// Dotted TOML path of bare segments, e.g. `defaults.history-limit`.
    pub key: &'static str,
    /// The section the key lives in.
    pub section: SettingSection,
    /// The value's shape.
    pub kind: SettingKind,
    /// One line, at most 72 characters, no trailing period.
    pub summary: &'static str,
    /// One to three sentences: what it does, the units, the gotcha.
    pub detail: &'static str,
    /// When a change takes effect.
    pub applies: Applies,
}

impl SettingSpec {
    /// The last dotted segment: the key as written inside its table.
    #[must_use]
    pub fn leaf(&self) -> &str {
        self.key.rsplit_once('.').map_or(self.key, |(_, leaf)| leaf)
    }

    /// Everything before the last segment: the table the key lives in.
    #[must_use]
    pub fn table(&self) -> &str {
        self.key.rsplit_once('.').map_or("", |(table, _)| table)
    }
}

// Integer bounds as `i64`.
const U16_MAX: i64 = u16::MAX as i64;
const U32_MAX: i64 = u32::MAX as i64;
const HISTORY_BYTES_MAX: i64 = MAX_HISTORY_BYTES as i64;
const AGENT_LOG_BYTES_MAX: i64 = MAX_AGENT_LOG_BYTES as i64;
const APPROVAL_TTL_MAX: i64 = crate::MAX_APPROVAL_TTL_SECS as i64;
const APPROVAL_MAX_PENDING_MAX: i64 = crate::MAX_APPROVAL_MAX_PENDING as i64;
const APPROVAL_MAX_PENDING_TOTAL_MAX: i64 = crate::MAX_APPROVAL_MAX_PENDING_TOTAL as i64;
/// A metadata cap below the server's own agent-session record write would
/// break session metadata (see `check::limits_findings`).
#[allow(
    clippy::cast_possible_wrap,
    reason = "MAX_AGENT_SESSION_RECORD_BYTES is a small compile-time constant (4096)"
)]
const METADATA_VALUE_BYTES_MIN: i64 =
    phux_protocol::wire::frame::MAX_AGENT_SESSION_RECORD_BYTES as i64;
const EVENT_JOURNAL_ENTRIES_MAX: i64 = MAX_EVENT_JOURNAL_ENTRIES as i64;
const EVENT_JOURNAL_BYTES_MAX: i64 = MAX_EVENT_JOURNAL_BYTES as i64;
const RETAIN_ON_EXIT_MAX_MAX: i64 = MAX_RETAIN_ON_EXIT_MAX as i64;
/// Editor caps (see the rows' detail text).
const WHICH_KEY_DELAY_MAX_MS: i64 = 60_000;
const VOICE_TIMEOUT_MAX_SECS: i64 = 3_600;

// Serde variant names of the schema enums.
const CLIPBOARD_WRITE: &[&str] = &["allow", "ask", "deny"];
const CLIPBOARD_READ: &[&str] = &["allow", "ask", "deny"];

const CWD_INHERITANCE: &[&str] = &[
    "inherit-focused",
    "home",
    "session-root",
    "last-cwd-per-window",
    "fixed",
];
const WINDOW_SIZE: &[&str] = &["smallest", "largest", "latest", "active", "manual"];
const KEEP_AWAKE: &[&str] = &["off", "while-agents-work", "always"];
const STATUS_POSITION: &[&str] = &["bottom", "top"];
const SIDEBAR_POSITION: &[&str] = &["left", "right"];
const NOTIFY_MODE: &[&str] = &["terminal", "system", "bell", "off"];
const NOTIFY_PROTOCOL: &[&str] = &["auto", "osc9", "osc777", "osc99"];
const FROM_PROGRAMS: &[&str] = &["off", "notes"];

/// Every scalar setting of the schema, in section then field order.
pub const CATALOG: &[SettingSpec] = &join_catalog();

mod catalog_defaults;
mod catalog_rest;
mod catalog_rune;
mod catalog_ui;

/// Rows in the whole catalogue.
const CATALOG_LEN: usize = catalog_defaults::ROWS.len()
    + catalog_ui::ROWS.len()
    + catalog_rune::ROWS.len()
    + catalog_rest::ROWS.len();

/// The `[defaults]` rows, the interface's, the desktop app's, then the rest, joined at
/// compile time.
const fn join_catalog() -> [SettingSpec; CATALOG_LEN] {
    let mut rows = [catalog_defaults::ROWS[0]; CATALOG_LEN];
    let parts: [&[SettingSpec]; 4] = [
        catalog_defaults::ROWS,
        catalog_ui::ROWS,
        catalog_rune::ROWS,
        catalog_rest::ROWS,
    ];
    let mut at = 0;
    let mut part = 0;
    while part < parts.len() {
        let mut i = 0;
        while i < parts[part].len() {
            rows[at] = parts[part][i];
            at += 1;
            i += 1;
        }
        part += 1;
    }
    rows
}

/// Render a value the way a settings page shows it: strings bare, `unset`
/// for absent, an array as shell-quoted words, anything else as TOML.
#[must_use]
pub fn render_value(value: Option<&toml::Value>) -> String {
    match value {
        None => "unset".to_owned(),
        Some(toml::Value::String(s)) => s.clone(),
        Some(toml::Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                toml::Value::String(word) => shell_quote(word),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join(" "),
        Some(number @ toml::Value::Float(_)) => short_number(number),
        Some(other) => other.to_string(),
    }
}

/// The schema keeps numbers as `f32`, so `1.3` comes back as
/// 1.2999999523162842: write the shortest text that is the same `f32`.
fn short_number(number: &toml::Value) -> String {
    number
        .clone()
        .try_into::<f32>()
        .map_or_else(|_| number.to_string(), |number| number.to_string())
}

/// Single-quote `word` when it contains anything a shell would interpret;
/// otherwise return it bare.
fn shell_quote(word: &str) -> String {
    let is_plain = !word.is_empty()
        && word.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    '_' | '-' | '.' | '/' | ':' | '=' | '@' | '%' | '+' | ',' | '{' | '}'
                )
        });
    if is_plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// Serialize a typed config back to a table, so every schema-defaulted key
/// is present.
fn schema_table(config: crate::Config, path: &Path) -> Result<toml::Table, ConfigError> {
    toml::Table::try_from(config).map_err(|err| ConfigError::parse(path, "", None, err.to_string()))
}

/// Walk a dotted path of bare segments into `table`.
fn value_at<'t>(table: &'t toml::Table, dotted: &str) -> Option<&'t toml::Value> {
    let mut segments = dotted.split('.');
    let mut current = table.get(segments.next()?)?;
    for segment in segments {
        current = current.as_table()?.get(segment)?;
    }
    Some(current)
}

/// The resolved layer stack of one config file.
///
/// Both tables round-trip through [`crate::Config`], so keys the schema
/// defaults (but `default.toml` leaves commented out) are present; optional
/// keys stay absent.
#[derive(Debug, Clone)]
pub struct SettingsSnapshot {
    effective: toml::Table,
    defaults: toml::Table,
    provenance: ConfigProvenance,
}

impl SettingsSnapshot {
    /// Resolve `user_input` (from `path`) with its full layer stack.
    ///
    /// # Errors
    ///
    /// Whatever [`crate::parse_with_defaults`] returns.
    pub fn load(user_input: &str, path: &Path) -> Result<Self, ConfigError> {
        let (merged, provenance) = crate::merged_config_with_provenance(user_input, path)?;
        let effective = schema_table(crate::deserialize_merged(merged, user_input, path)?, path)?;
        let defaults = schema_table(crate::parse_with_defaults("", path)?, path)?;
        Ok(Self {
            effective,
            defaults,
            provenance,
        })
    }

    /// Read the file at `path` and resolve its layer stack; a missing file
    /// is empty.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Io`] when the file cannot be read, else as [`Self::load`].
    pub fn read(path: &Path) -> Result<Self, ConfigError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(ConfigError::Io(err)),
        };
        Self::load(&text, path)
    }

    /// The effective value at a dotted key (catalogue or `theme.<slot>`).
    #[must_use]
    pub fn value_at(&self, dotted_key: &str) -> Option<&toml::Value> {
        value_at(&self.effective, dotted_key)
    }

    /// The layer above the embedded defaults that set `dotted_key`, if any.
    #[must_use]
    pub fn origin_at(&self, dotted_key: &str) -> Option<&LayerSource> {
        let origin = self.provenance.keys.get(dotted_key)?;
        self.provenance
            .layers
            .get(origin.layer)
            .filter(|layer| **layer != LayerSource::Defaults)
    }

    /// What a 2.0 server does instead of what someone set here, if it makes
    /// a difference.
    #[must_use]
    pub fn unused_at(&self, dotted_key: &str) -> Option<&'static crate::unused::Unused> {
        self.origin_at(dotted_key)?;
        crate::unused::of(dotted_key, self.value_at(dotted_key)?)
    }

    /// The shipped default at a dotted key, if any.
    #[must_use]
    pub fn default_at(&self, dotted_key: &str) -> Option<&toml::Value> {
        value_at(&self.defaults, dotted_key)
    }
}

#[cfg(test)]
mod tests;
