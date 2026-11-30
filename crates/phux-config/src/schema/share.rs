//! `[share]`: named folders the server serves to its owner.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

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
fn default_excludes() -> Vec<String> {
    phux_protocol::share::path::DEFAULT_EXCLUDES
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

/// `[share]`: one switch, the folders it serves, and the safety rails
/// (`docs/share.md`).
///
/// On by default, so the server advertises `SHARE`. `enabled = false`
/// clears that advertisement and answers the command `UNAVAILABLE`.
/// Omitted quota and trash keys take the shipped defaults; `excludes = []`
/// lists and serves every name.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct ShareCfg {
    /// Serve `phux share`. On, the server advertises `SHARE`. Off, nothing
    /// is advertised and every `SHARE` command is `UNAVAILABLE`.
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
    /// before the next removal is held for `phux share confirm`.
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

const fn default_enabled() -> bool {
    true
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
    /// The name commands use. Letters, digits, `_`, and `-`, at most 64
    /// characters, starting with a letter or digit.
    pub name: String,
    /// The directory. `~` is this user's home. The home directory and its
    /// parents (`/home`, `/Users`, any ASCII case), `/`, system directories,
    /// and anything inside a `.git` directory are refused. A missing path
    /// is resolved from the longest existing prefix, so a symlink such as
    /// `/tmp` -> `/private/tmp` is not what `openat(O_NOFOLLOW)` later walks.
    pub path: String,
}

/// Whether `name` can be a share name and a database file name.
#[must_use]
pub fn valid_share_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    name.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Expand a leading `~` or `$HOME` and check the share root.
///
/// # Errors
///
/// A string naming why the path is refused.
pub fn resolve_share_root(text: &str) -> Result<PathBuf, String> {
    let expanded = expand_home(text)?;
    let candidate = canonicalize_existing_prefix(&expanded)?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    phux_protocol::share::path::validate_share_root(&candidate, home.as_deref())
        .map_err(|error| error.to_string())?;
    Ok(candidate)
}

/// Canonicalize the longest existing prefix of `path` and join the
/// missing suffix back on. A path whose parent is a symlink then names
/// the symlink's target, which `openat(O_NOFOLLOW)` can open.
fn canonicalize_existing_prefix(path: &std::path::Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Ok(PathBuf::new());
    }
    if path.exists() {
        return path
            .canonicalize()
            .map_err(|error| format!("could not resolve {}: {error}", path.display()));
    }
    let mut suffix = Vec::new();
    let mut cursor = path.to_path_buf();
    while !cursor.exists() {
        let Some(name) = cursor.file_name().map(std::ffi::OsStr::to_os_string) else {
            return Ok(path.to_path_buf());
        };
        suffix.push(name);
        if !cursor.pop() {
            return Ok(path.to_path_buf());
        }
    }
    let mut resolved = cursor
        .canonicalize()
        .map_err(|error| format!("could not resolve {}: {error}", cursor.display()))?;
    for name in suffix.iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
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
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{
        DEFAULT_SHARE_BULK_DELETE_LIMIT, DEFAULT_SHARE_BYTES, DEFAULT_SHARE_FILE_BYTES,
        DEFAULT_SHARE_TRASH_TTL_SECS, DEFAULT_SHARE_WRITE_RATE_BYTES, resolve_share_root,
    };

    #[test]
    fn an_older_config_drops_uplink_credentials_when_it_sees_share() {
        // `Config`, `UplinkConfigEntry`, and the workload `RegistryRecord`
        // use `deny_unknown_fields`. An older build that does not know
        // `[share]` fails the whole file, so the uplink key is not loaded.
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Older {
            #[serde(default)]
            uplink: Vec<crate::UplinkConfigEntry>,
        }
        let text = r#"
            [share]
            enabled = true

            [[uplink]]
            name = "hub"
            hub = "hub.example:8788"
            ca-fingerprint = "sha256:ab"
            client-cert = "/certs/client.pem"
            client-key = "/certs/client.key"
        "#;
        if let Ok(older) = toml::from_str::<Older>(text) {
            panic!("loaded {} uplink credentials", older.uplink.len());
        }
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
        let config = crate::parse_str(text, std::path::Path::new("config.toml")).expect("parse");
        let share = config.share;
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
    fn a_missing_root_under_a_symlink_resolves_the_existing_prefix() {
        let scratch = std::env::temp_dir().join(format!(
            "phux-share-root-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let real = scratch.join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = scratch.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let missing = link.join("shares").join("notes");
        let resolved = resolve_share_root(&missing.display().to_string()).expect("resolve");
        assert_eq!(resolved, real.join("shares").join("notes"));
        assert!(!resolved.exists());
        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn home_and_users_are_refused_as_share_roots() {
        for root in ["/home", "/Users", "/HOME"] {
            let error = resolve_share_root(root).unwrap_err();
            assert!(
                error.contains("/home") || error.contains("/Users"),
                "{root}: {error}"
            );
        }
        assert!(resolve_share_root("/home/example/shares/notes").is_ok());
    }

    #[test]
    fn an_unknown_field_on_an_uplink_entry_is_refused() {
        let text = r#"
            [[uplink]]
            name = "hub"
            hub = "hub.example:8788"
            ca-fingerprint = "sha256:ab"
            client-cert = "/certs/client.pem"
            client-key = "/certs/client.key"
            share = true
        "#;
        assert!(crate::parse_str(text, std::path::Path::new("config.toml")).is_err());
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
