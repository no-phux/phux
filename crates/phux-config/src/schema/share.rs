//! `[share]`: named folders the server serves to its owner.
//!
//! On by default. `enabled = false` refuses the share channel. Each
//! `[[share.entries]]` folder is a name, a path, and how a full join may
//! use it. `joined` is the access a positive full-join marker receives;
//! `exclude` drops named machines from that implicit grant. An explicit
//! share credential is not governed by either field. An empty `entries`
//! list exposes nothing.

use serde::{Deserialize, Serialize};

use phux_protocol::share::{ShareAccess, ShareScope};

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

/// Whether `name` is a share-grant name: 1 to 64 bytes of `a-z`, `0-9`, and `-`.
///
/// The same rule as `ShareScope::from_target` in `phux-protocol`.
#[must_use]
pub fn valid_share_name(name: &str) -> bool {
    ShareScope::from_target(ShareAccess::Read, name).is_ok()
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_SHARE_BULK_DELETE_LIMIT, DEFAULT_SHARE_BYTES, DEFAULT_SHARE_FILE_BYTES,
        DEFAULT_SHARE_TRASH_TTL_SECS, DEFAULT_SHARE_WRITE_RATE_BYTES, JoinedAccess,
        valid_share_name,
    };

    #[test]
    fn share_names_use_the_grant_grammar() {
        assert!(valid_share_name("my-notes"));
        assert!(valid_share_name("a"));
        assert!(valid_share_name(&"a".repeat(64)));
        assert!(!valid_share_name("My_Notes"));
        assert!(!valid_share_name("Notes"));
        assert!(!valid_share_name("my_notes"));
        assert!(!valid_share_name(""));
        assert!(!valid_share_name(&"a".repeat(65)));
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
