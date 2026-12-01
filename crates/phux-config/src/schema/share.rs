#![allow(
    clippy::redundant_pub_crate,
    reason = "private module; pub(crate) keeps unreachable_pub quiet"
)]

//! `[share]`: named folders the server serves to its owner.
//!
//! On by default. `enabled = false` refuses the share channel. Each
//! `[[share.entries]]` folder is a name, a path, and how a full join may
//! use it. `joined` is the access a positive full-join marker receives;
//! `exclude` drops named machines from that implicit grant. An explicit
//! share credential is not governed by either field. An empty `entries`
//! list exposes nothing.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use phux_protocol::share::ShareName;

/// What `phux config check` and the server log say about a v0.174.0 `[[share]]`.
pub(crate) const LEGACY_SHARE_WARNING: &str =
    "`[[share]]` is deprecated: move entries to `[[share.entries]]` and add `path`";

/// One gibibyte. The shipped file quota, and the protocol ceiling.
pub const DEFAULT_SHARE_FILE_BYTES: u64 = 1024 * 1024 * 1024;
/// Ten gibibytes. The shipped quota for one share, live files plus trash.
pub const DEFAULT_SHARE_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// Bytes one credential may write during [`DEFAULT_SHARE_WRITE_RATE_WINDOW_SECS`].
pub const DEFAULT_SHARE_WRITE_RATE_BYTES: u64 = 32 * 1024 * 1024;
/// The write-rate window, in seconds.
pub const DEFAULT_SHARE_WRITE_RATE_WINDOW_SECS: u64 = 10;
/// How long a removed file stays in `.phux-share/trash`, in seconds. One hour.
pub const DEFAULT_SHARE_TRASH_TTL_SECS: u64 = 3600;
/// Removals one credential may complete in [`DEFAULT_SHARE_BULK_DELETE_WINDOW_SECS`]
/// before the next one is held.
pub const DEFAULT_SHARE_BULK_DELETE_LIMIT: u32 = 20;
/// The bulk-delete window, in seconds.
pub const DEFAULT_SHARE_BULK_DELETE_WINDOW_SECS: u64 = 10;

const fn default_max_file_bytes() -> u64 {
    DEFAULT_SHARE_FILE_BYTES
}
const fn default_max_share_bytes() -> u64 {
    DEFAULT_SHARE_BYTES
}
const fn default_write_rate_bytes() -> u64 {
    DEFAULT_SHARE_WRITE_RATE_BYTES
}
const fn default_write_rate_window_secs() -> u64 {
    DEFAULT_SHARE_WRITE_RATE_WINDOW_SECS
}
const fn default_trash_ttl_secs() -> u64 {
    DEFAULT_SHARE_TRASH_TTL_SECS
}
const fn default_bulk_delete_limit() -> u32 {
    DEFAULT_SHARE_BULK_DELETE_LIMIT
}
const fn default_bulk_delete_window_secs() -> u64 {
    DEFAULT_SHARE_BULK_DELETE_WINDOW_SECS
}

/// Names a share store hides. The same list the protocol path module ships.
fn default_excludes() -> Vec<String> {
    [".git", ".env", "node_modules", ".venv", "target"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

const fn default_enabled() -> bool {
    true
}

/// How a full-joined machine may use one configured share.
///
/// The wire values are `rw`, `ro`, and `none`. The default is read-write.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum JoinedAccess {
    /// Read and write the folder.
    #[default]
    Rw,
    /// Read the folder.
    Ro,
    /// The folder is not part of the implicit full-join grant.
    #[serde(rename = "none")]
    None,
}

/// `[share]`: one switch, the folders it serves, and the safety rails.
///
/// On by default, so the server answers the share channel. `enabled = false`
/// refuses that channel and lists nothing. Omitted quota and trash keys take
/// the shipped defaults; `excludes = []` lists every name.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct ShareCfg {
    /// Serve the share channel. Off, the channel refuses and lists nothing.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// The folders. Each `name` is the name a command uses.
    #[serde(default)]
    pub entries: Vec<ShareEntry>,
    /// Seconds a removed file stays in `.phux-share/trash`.
    #[serde(default = "default_trash_ttl_secs")]
    pub trash_ttl_secs: u64,
    /// Most bytes one file may hold. The protocol ceiling is
    /// [`DEFAULT_SHARE_FILE_BYTES`].
    #[serde(default = "default_max_file_bytes")]
    pub max_file_bytes: u64,
    /// Most bytes one share may hold, counting live files and trash.
    #[serde(default = "default_max_share_bytes")]
    pub max_share_bytes: u64,
    /// Bytes one credential may write during `write_rate_window_secs`.
    #[serde(default = "default_write_rate_bytes")]
    pub write_rate_bytes: u64,
    /// Seconds in one write-rate window.
    #[serde(default = "default_write_rate_window_secs")]
    pub write_rate_window_secs: u64,
    /// Removals one credential may complete in `bulk_delete_window_secs`
    /// before the next removal is held.
    #[serde(default = "default_bulk_delete_limit")]
    pub bulk_delete_limit: u32,
    /// Seconds in one bulk-delete window.
    #[serde(default = "default_bulk_delete_window_secs")]
    pub bulk_delete_window_secs: u64,
    /// Directory and file names that are listed and refused for read,
    /// write, and removal. Compared with the same fold as `.git`.
    #[serde(default = "default_excludes")]
    pub excludes: Vec<String>,
}

impl Default for ShareCfg {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
            entries: Vec::new(),
            trash_ttl_secs: default_trash_ttl_secs(),
            max_file_bytes: default_max_file_bytes(),
            max_share_bytes: default_max_share_bytes(),
            write_rate_bytes: default_write_rate_bytes(),
            write_rate_window_secs: default_write_rate_window_secs(),
            bulk_delete_limit: default_bulk_delete_limit(),
            bulk_delete_window_secs: default_bulk_delete_window_secs(),
            excludes: default_excludes(),
        }
    }
}

/// One folder, `[[share.entries]]`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShareEntry {
    /// Share folder name: 1 to 64 bytes of `a-z`, `0-9`, and `-`.
    pub name: String,
    /// The directory, kept as written. `~` is not expanded here.
    pub path: String,
    /// Access a full join receives on this folder. Default `rw`.
    #[serde(default)]
    pub joined: JoinedAccess,
    /// Satellite names that do not receive the implicit grant on this folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}

/// One `[[share]]` entry from v0.174.0. It has no `path`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LegacyShareEntry {
    /// Share folder name.
    pub name: String,
    /// Access a full join receives on this folder. Default `rw`.
    #[serde(default)]
    pub joined: JoinedAccess,
    /// Satellite names that do not receive the implicit grant on this folder.
    #[serde(default)]
    pub exclude: Vec<String>,
}

impl LegacyShareEntry {
    fn into_entry(self) -> ShareEntry {
        ShareEntry {
            name: self.name,
            path: String::new(),
            joined: self.joined,
            exclude: self.exclude,
        }
    }
}

/// Whether `name` is a share name: 1 to 64 bytes of `a-z`, `0-9`, and `-`.
///
/// [`ShareName::parse`], not a grant target: `notes/docs` is a prefix, not a name.
#[must_use]
pub fn valid_share_name(name: &str) -> bool {
    ShareName::parse(name).is_ok()
}

/// Read `[share]` or a v0.174.0 `[[share]]` array.
///
/// A table reports its own error. An array becomes [`ShareCfg`] with
/// `enabled` on and an empty `path` on every entry. Anything else errors.
pub(super) fn deserialize_share<'de, D>(deserializer: D) -> Result<ShareCfg, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = toml::Value::deserialize(deserializer).map_err(serde::de::Error::custom)?;
    match value {
        toml::Value::Table(table) => ShareCfg::deserialize(toml::Value::Table(table))
            .map_err(|err| serde::de::Error::custom(first_line(&err.to_string()))),
        toml::Value::Array(items) => legacy_share(items).map_err(serde::de::Error::custom),
        other => Err(serde::de::Error::custom(format!(
            "invalid type: {}, expected a [share] table or a [[share]] array",
            value_kind(&other)
        ))),
    }
}

fn legacy_share(items: Vec<toml::Value>) -> Result<ShareCfg, String> {
    let entries = Vec::<LegacyShareEntry>::deserialize(toml::Value::Array(items))
        .map_err(|err| first_line(&err.to_string()))?;
    warn_legacy_share_once();
    Ok(ShareCfg {
        enabled: true,
        entries: entries
            .into_iter()
            .map(LegacyShareEntry::into_entry)
            .collect(),
        ..ShareCfg::default()
    })
}

/// Set after the first legacy `[[share]]` warning. A config watch re-parses
/// the file on every tick; one line is enough.
static LEGACY_SHARE_WARNED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Serializes the once-flag with tests that reset it. `std::sync::Mutex` is
/// not re-entrant, so the holder skips a second lock on this thread.
/// Production does not take this lock: a tracing subscriber that re-enters
/// config load would deadlock.
#[cfg(test)]
static LEGACY_SHARE_WARN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
std::thread_local! {
    static LEGACY_SHARE_WARN_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn legacy_share_warn_lock() -> std::sync::MutexGuard<'static, ()> {
    LEGACY_SHARE_WARN_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One warning for the process. The test build holds the mutex above; the
/// library build is only the atomic swap.
fn warn_legacy_share_once() {
    #[cfg(test)]
    let _guard = {
        let held = LEGACY_SHARE_WARN_HELD.with(std::cell::Cell::get);
        if held {
            None
        } else {
            Some(legacy_share_warn_lock())
        }
    };
    if LEGACY_SHARE_WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    tracing::warn!("{LEGACY_SHARE_WARNING}");
}

#[cfg(test)]
fn reset_legacy_share_warning() {
    LEGACY_SHARE_WARNED.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
struct ReleaseLegacyShareWarn;

#[cfg(test)]
impl Drop for ReleaseLegacyShareWarn {
    fn drop(&mut self) {
        LEGACY_SHARE_WARN_HELD.with(|held| held.set(false));
    }
}

/// Hold the once-flag lock for `body`, including its parses.
#[cfg(test)]
fn with_legacy_share_warning_lock(body: impl FnOnce()) {
    let _guard = legacy_share_warn_lock();
    LEGACY_SHARE_WARN_HELD.with(|held| held.set(true));
    let _release = ReleaseLegacyShareWarn;
    body();
}

fn first_line(message: &str) -> String {
    message.lines().next().unwrap_or(message).to_owned()
}

const fn value_kind(value: &toml::Value) -> &'static str {
    match value {
        toml::Value::String(_) => "string",
        toml::Value::Integer(_) => "integer",
        toml::Value::Float(_) => "float",
        toml::Value::Boolean(_) => "boolean",
        toml::Value::Datetime(_) => "datetime",
        toml::Value::Array(_) => "array",
        toml::Value::Table(_) => "table",
    }
}

/// JSON Schema for `share`: the table, or the deprecated v0.174.0 array.
pub(super) fn share_config_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let table = generator.subschema_for::<ShareCfg>();
    let mut legacy = generator.subschema_for::<Vec<LegacyShareEntry>>();
    if let Some(object) = legacy.as_object_mut() {
        object.insert("deprecated".to_owned(), serde_json::Value::Bool(true));
        object.insert(
            "description".to_owned(),
            serde_json::Value::String(LEGACY_SHARE_WARNING.to_owned()),
        );
    }
    let value = serde_json::json!({
        "description": "A `[share]` table, or the deprecated v0.174.0 `[[share]]` array.",
        "anyOf": [table, legacy],
    });
    schemars::Schema::try_from(value).unwrap_or(table)
}

/// Expand a leading `~` or `$HOME` and check the share root.
///
/// # Errors
///
/// A string naming why the path is refused.
pub fn resolve_share_root(text: &str) -> Result<PathBuf, String> {
    let expanded = expand_home(text)?;
    let candidate = if expanded.exists() {
        expanded
            .canonicalize()
            .map_err(|error| format!("could not resolve {}: {error}", expanded.display()))?
    } else {
        expanded
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    phux_protocol::share::path::validate_share_root(&candidate, home.as_deref())
        .map_err(|error| error.to_string())?;
    Ok(candidate)
}

fn expand_home(text: &str) -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME");
    if text == "~" || text == "$HOME" {
        return home
            .map(PathBuf::from)
            .ok_or_else(|| "HOME is not set".to_owned());
    }
    if let Some(rest) = text
        .strip_prefix("~/")
        .or_else(|| text.strip_prefix("$HOME/"))
    {
        let mut path = home
            .map(PathBuf::from)
            .ok_or_else(|| "HOME is not set".to_owned())?;
        path.push(rest);
        return Ok(path);
    }
    Ok(PathBuf::from(text))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tracing::span::{Attributes, Id, Record};
    use tracing::{Event, Metadata, Subscriber};

    use super::{
        DEFAULT_SHARE_BULK_DELETE_LIMIT, DEFAULT_SHARE_BYTES, DEFAULT_SHARE_FILE_BYTES,
        DEFAULT_SHARE_TRASH_TTL_SECS, DEFAULT_SHARE_WRITE_RATE_BYTES, JoinedAccess,
        valid_share_name,
    };

    /// Counts warning events. Used to prove a reload does not repeat one.
    struct WarningCount(Arc<AtomicUsize>);

    impl Subscriber for WarningCount {
        fn enabled(&self, metadata: &Metadata<'_>) -> bool {
            *metadata.level() <= tracing::Level::WARN
        }

        fn new_span(&self, _: &Attributes<'_>) -> Id {
            Id::from_u64(1)
        }

        fn record(&self, _: &Id, _: &Record<'_>) {}

        fn record_follows_from(&self, _: &Id, _: &Id) {}

        fn event(&self, event: &Event<'_>) {
            if *event.metadata().level() <= tracing::Level::WARN {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }

        fn enter(&self, _: &Id) {}

        fn exit(&self, _: &Id) {}
    }

    #[test]
    fn share_names_use_the_grant_grammar() {
        assert!(valid_share_name("my-notes"));
        assert!(valid_share_name("a"));
        assert!(valid_share_name(&"a".repeat(64)));
        assert!(!valid_share_name("My_Notes"));
        assert!(!valid_share_name("Notes"));
        assert!(!valid_share_name("my_notes"));
        assert!(!valid_share_name("notes/docs"));
        assert!(!valid_share_name("/notes"));
        assert!(!valid_share_name("notes/"));
        assert!(!valid_share_name(""));
        assert!(!valid_share_name(&"a".repeat(65)));
    }

    #[test]
    fn a_v0_174_share_array_loads_with_an_empty_path() {
        let text = "[[share]]\nname = \"notes\"\njoined = \"ro\"\nexclude = [\"sandbox\"]\n";
        let share = crate::parse_str(text, std::path::Path::new("config.toml"))
            .expect("a v0.174.0 [[share]] still loads")
            .share;
        assert!(share.enabled);
        assert_eq!(share.entries.len(), 1);
        let entry = &share.entries[0];
        assert_eq!(entry.name, "notes");
        assert!(
            entry.path.is_empty(),
            "path is empty until the file is migrated"
        );
        assert_eq!(entry.joined, JoinedAccess::Ro);
        assert_eq!(entry.exclude, ["sandbox"]);
    }

    #[test]
    fn an_empty_legacy_share_list_parses_to_no_entries() {
        let share = crate::parse_str("share = []\n", std::path::Path::new("config.toml"))
            .expect("an empty [[share]] list is not an error")
            .share;
        assert!(share.enabled);
        assert!(share.entries.is_empty());
    }

    #[test]
    fn a_legacy_share_warning_is_emitted_once_across_reloads() {
        let warnings = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let subscriber = WarningCount(std::sync::Arc::clone(&warnings));
        let text = "[[share]]\nname = \"notes\"\njoined = \"ro\"\n";
        super::with_legacy_share_warning_lock(|| {
            super::reset_legacy_share_warning();
            tracing::subscriber::with_default(subscriber, || {
                for _ in 0..3 {
                    let share = crate::parse_str(text, std::path::Path::new("config.toml"))
                        .expect("legacy share reloads")
                        .share;
                    assert_eq!(share.entries.len(), 1);
                }
            });
        });
        assert_eq!(
            warnings.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "a config watch must not repeat the deprecation warning"
        );
    }

    #[test]
    fn a_garbage_share_value_is_still_an_error() {
        for text in [
            "share = 1\n",
            "share = \"notes\"\n",
            "[[share]]\nname = \"notes\"\nroot = \"/tmp\"\n",
            "[[share]]\nname = \"notes\"\n\n[[share]]\njoined = \"ro\"\n",
        ] {
            assert!(
                crate::parse_str(text, std::path::Path::new("config.toml")).is_err(),
                "{text}"
            );
        }
    }

    #[test]
    fn joined_and_exclude_round_trip_and_path_is_required() {
        let text = r#"
            [share]
            [[share.entries]]
            name = "notes"
            path = "~/phux-shares/notes"
            joined = "ro"
            exclude = ["sandbox"]
        "#;
        let config = crate::parse_str(text, std::path::Path::new("config.toml")).expect("parse");
        let entry = &config.share.entries[0];
        assert_eq!(entry.name, "notes");
        assert_eq!(entry.path, "~/phux-shares/notes");
        assert_eq!(entry.joined, JoinedAccess::Ro);
        assert_eq!(entry.exclude, ["sandbox"]);
        assert!(config.share.enabled);

        let missing = "[[share.entries]]\nname = \"notes\"\n";
        assert!(
            crate::parse_str(missing, std::path::Path::new("config.toml")).is_err(),
            "path is required"
        );

        let defaults = crate::parse_str(
            "[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\n",
            std::path::Path::new("config.toml"),
        )
        .expect("name and path are enough");
        assert_eq!(defaults.share.entries[0].joined, JoinedAccess::Rw);
        assert!(defaults.share.entries[0].exclude.is_empty());
        let closed = crate::parse_str(
            "[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\njoined = \"none\"\n",
            std::path::Path::new("config.toml"),
        )
        .expect("none parses");
        assert_eq!(closed.share.entries[0].joined, JoinedAccess::None);
    }

    #[test]
    fn unknown_share_fields_are_refused() {
        let entry = "[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\nroot = \"/tmp\"\n";
        let err = crate::parse_str(entry, std::path::Path::new("config.toml"))
            .expect_err("unknown entry keys fail closed");
        assert!(err.to_string().contains("root"), "{err}");

        let table = "[share]\nnope = true\n";
        let err = crate::parse_str(table, std::path::Path::new("config.toml"))
            .expect_err("unknown table keys fail closed");
        assert!(err.to_string().contains("nope"), "{err}");
    }

    #[test]
    fn omitted_share_rails_take_the_shipped_defaults() {
        let text = r#"
            [share]
            enabled = true

            [[share.entries]]
            name = "notes"
            path = "/var/phux-shares/notes"
        "#;
        let share = crate::parse_str(text, std::path::Path::new("config.toml"))
            .expect("parse")
            .share;
        assert!(share.enabled);
        assert_eq!(share.max_file_bytes, DEFAULT_SHARE_FILE_BYTES);
        assert_eq!(share.max_share_bytes, DEFAULT_SHARE_BYTES);
        assert_eq!(share.write_rate_bytes, DEFAULT_SHARE_WRITE_RATE_BYTES);
        assert_eq!(share.trash_ttl_secs, DEFAULT_SHARE_TRASH_TTL_SECS);
        assert_eq!(share.bulk_delete_limit, DEFAULT_SHARE_BULK_DELETE_LIMIT);
        assert_eq!(
            share.excludes,
            vec![".git", ".env", "node_modules", ".venv", "target"]
        );
    }

    #[test]
    fn share_is_on_unless_the_config_turns_it_off() {
        assert!(crate::ShareCfg::default().enabled);
        let on =
            crate::parse_with_defaults("", std::path::Path::new("config.toml")).expect("defaults");
        assert!(on.share.enabled);
        assert!(on.share.entries.is_empty());
        let off = crate::parse_with_defaults(
            "[share]\nenabled = false\n",
            std::path::Path::new("config.toml"),
        )
        .expect("explicit off");
        assert!(!off.share.enabled);
    }
}
