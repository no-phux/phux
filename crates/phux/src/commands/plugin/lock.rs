//! Managed-install lockfile (`plugins.lock`): records where every
//! `phux plugin install`ed package came from — the source kind, the
//! original ref (git URL / local path), the requested branch or tag, the
//! subdirectory inside a git clone, and the resolved commit for git sources —
//! so `phux plugin update` can re-fetch deterministically without re-asking
//! the user.

use std::path::{Path, PathBuf};

use phux_config::plugin::PluginManifestBuild;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Lockfile name inside the managed plugins directory.
pub(super) const LOCKFILE_NAME: &str = "plugins.lock";

const LOCKFILE_VERSION: u16 = 2;

/// The whole `plugins.lock` document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct PluginLockFile {
    /// Lockfile format version.
    pub(super) version: u16,
    /// One entry per installed plugin, sorted by id.
    #[serde(default, rename = "plugin")]
    pub(super) plugins: Vec<PluginLockEntry>,
}

impl Default for PluginLockFile {
    fn default() -> Self {
        Self {
            version: LOCKFILE_VERSION,
            plugins: Vec::new(),
        }
    }
}

/// One installed plugin's provenance.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct PluginLockEntry {
    /// Plugin id from its manifest; also names the install directory.
    pub(super) id: String,
    /// How the package was fetched.
    pub(super) source: PluginSourceKind,
    /// Original ref: git URL, or the absolute local directory/tarball path.
    #[serde(rename = "ref")]
    pub(super) source_ref: String,
    /// Requested branch or tag (`--rev`), git sources only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) branch: Option<String>,
    /// Subdirectory of a git clone that holds `phux-plugin.toml`.
    /// Absent for root plugins and for locks written before subdirectory
    /// installs, which still deserialize.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) subdir: Option<String>,
    /// Resolved commit hash, git sources only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) rev: Option<String>,
    /// SHA-256 of the `[[build]]` steps last approved with `--yes` or a
    /// terminal answer. Absent when the plugin has no build steps, or the
    /// install predates this field (an update then asks again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) build_steps: Option<String>,
    /// Source tree digest before builds, distinct from nondeterministic output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) source_digest: Option<String>,
    /// Exact installed tree digest, including build output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) content_digest: Option<String>,
    /// Immutable revision path relative to the managed directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) directory: Option<String>,
    /// Explicit unresolved v1 provenance retained when a mixed lock is upgraded.
    /// A v2 entry without either exact identity or this marker is malformed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) legacy_snapshot: bool,
}

/// SHA-256 of approved `[[build]]` steps. `None` when there are none.
///
/// Encoding is a count of steps, then for each step a presence marker
/// (`0` when `platforms` is omitted, `1` when the key is set), the
/// platform names as `len:bytes` when present, and each argument as
/// `len:bytes`. Omitted platforms run on every platform; `platforms = []`
/// runs on none, so those hashes differ. A length prefix keeps
/// `["a\u{1f}b","c"]` distinct from `["a","b\u{1f}c"]`. A lockfile written
/// with an older encoding does not match and `update` asks again.
pub(super) fn hash_build_steps(steps: &[PluginManifestBuild]) -> Option<String> {
    if steps.is_empty() {
        return None;
    }
    let mut hasher = Sha256::new();
    feed_count(&mut hasher, steps.len());
    for step in steps {
        match &step.platforms {
            None => feed_count(&mut hasher, 0),
            Some(platforms) => {
                feed_count(&mut hasher, 1);
                feed_count(&mut hasher, platforms.len());
                for platform in platforms {
                    feed_bytes(&mut hasher, format!("{platform:?}").as_bytes());
                }
            }
        }
        feed_count(&mut hasher, step.command.len());
        for arg in &step.command {
            feed_bytes(&mut hasher, arg.as_bytes());
        }
    }
    Some(crate::commands::update::apply::hex_lower(
        &hasher.finalize(),
    ))
}

fn feed_count(hasher: &mut Sha256, count: usize) {
    hasher.update(format!("{count}:").as_bytes());
}

fn feed_bytes(hasher: &mut Sha256, bytes: &[u8]) {
    feed_count(hasher, bytes.len());
    hasher.update(bytes);
}

/// Source kinds `phux plugin install` accepts.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum PluginSourceKind {
    /// Cloned from a git URL with the system `git`.
    Git,
    /// Copied from a local directory.
    Dir,
    /// Extracted from a local tarball with the system `tar`.
    Tarball,
}

impl std::fmt::Display for PluginSourceKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Git => "git",
            Self::Dir => "dir",
            Self::Tarball => "tarball",
        })
    }
}

/// Path of the lockfile inside `plugins_dir`.
pub(super) fn lockfile_path(plugins_dir: &Path) -> PathBuf {
    plugins_dir.join(LOCKFILE_NAME)
}

/// Read the lockfile, treating a missing file as an empty lock.
///
/// A lockfile from a newer format is refused. Every caller writes the file
/// back, which would drop what this binary does not understand, and the file
/// records which build steps were approved.
pub(super) fn read_lockfile(plugins_dir: &Path) -> Result<PluginLockFile, String> {
    let path = lockfile_path(plugins_dir);
    let input = match std::fs::read_to_string(&path) {
        Ok(input) => input,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(PluginLockFile::default());
        }
        Err(err) => return Err(format!("could not read {}: {err}", path.display())),
    };
    parse_lockfile(plugins_dir, &input)
}

/// Parse the exact bytes observed under a read fence, without a second read.
pub(super) fn parse_lockfile(plugins_dir: &Path, input: &str) -> Result<PluginLockFile, String> {
    let path = lockfile_path(plugins_dir);
    let mut lock: PluginLockFile = toml::from_str(input)
        .map_err(|err| format!("could not parse {}: {err}", path.display()))?;
    if lock.version > LOCKFILE_VERSION {
        return Err(format!(
            "{} is version {}, newer than this phux reads ({LOCKFILE_VERSION}); upgrade phux",
            path.display(),
            lock.version
        ));
    }
    mark_v1_entries(&mut lock);
    validate_entries(&lock)?;
    Ok(lock)
}

pub(super) fn mark_v1_entries(lock: &mut PluginLockFile) {
    if lock.version != 1 {
        return;
    }
    for entry in &mut lock.plugins {
        if entry.directory.is_none()
            && entry.content_digest.is_none()
            && entry.source_digest.is_none()
        {
            entry.legacy_snapshot = true;
        }
    }
}

fn validate_entries(lock: &PluginLockFile) -> Result<(), String> {
    if lock.version == 0 {
        return Err("plugins.lock has unsupported version 0".to_owned());
    }
    let mut ids = std::collections::BTreeSet::new();
    for entry in &lock.plugins {
        super::install::validate_lock_identity(entry)?;
        if !ids.insert(&entry.id) {
            return Err(format!("duplicate plugin id {} in plugins.lock", entry.id));
        }
    }
    Ok(())
}

/// Write the lockfile (entries sorted by id for stable diffs).
///
/// The package writer holds the store lock through config and lock publication.
pub(super) fn write_lockfile(plugins_dir: &Path, lock: &PluginLockFile) -> Result<(), String> {
    let mut lock = lock.clone();
    mark_v1_entries(&mut lock);
    lock.version = LOCKFILE_VERSION;
    lock.plugins.sort_by(|a, b| a.id.cmp(&b.id));
    let rendered = toml::to_string_pretty(&lock)
        .map_err(|err| format!("could not render {LOCKFILE_NAME}: {err}"))?;
    std::fs::create_dir_all(plugins_dir)
        .map_err(|err| format!("could not create {}: {err}", plugins_dir.display()))?;
    let path = lockfile_path(plugins_dir);
    super::publication::atomic_write(&path, &rendered)
}

/// Insert or replace the entry with `entry.id`.
pub(super) fn upsert_entry(lock: &mut PluginLockFile, entry: PluginLockEntry) {
    if let Some(existing) = lock.plugins.iter_mut().find(|e| e.id == entry.id) {
        *existing = entry;
    } else {
        lock.plugins.push(entry);
    }
}

#[cfg(test)]
mod tests {

    use super::{PluginLockEntry, PluginLockFile, PluginSourceKind, read_lockfile, upsert_entry};

    fn sample_lock() -> PluginLockFile {
        PluginLockFile {
            version: 1,
            plugins: vec![
                PluginLockEntry {
                    id: "example.git-plugin".to_owned(),
                    source: PluginSourceKind::Git,
                    source_ref: "https://example.invalid/plugin.git".to_owned(),
                    branch: Some("main".to_owned()),
                    subdir: Some("plugins/demo".to_owned()),
                    rev: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
                    build_steps: Some("abc".to_owned()),
                    source_digest: None,
                    content_digest: None,
                    directory: None,
                    legacy_snapshot: false,
                },
                PluginLockEntry {
                    id: "example.dir-plugin".to_owned(),
                    source: PluginSourceKind::Dir,
                    source_ref: "/srv/plugins/dir-plugin".to_owned(),
                    branch: None,
                    subdir: None,
                    rev: None,
                    build_steps: None,
                    source_digest: None,
                    content_digest: None,
                    directory: None,
                    legacy_snapshot: false,
                },
            ],
        }
    }

    /// A missing lockfile reads as the empty default rather than an error,
    /// so the first `phux plugin install` needs no bootstrap step.
    #[test]
    fn missing_lockfile_reads_as_default() {
        let dir = tempfile::TempDir::new().unwrap();

        let read = read_lockfile(dir.path()).unwrap();

        assert_eq!(read, PluginLockFile::default());
        assert_eq!(read.version, 2);
        assert!(read.plugins.is_empty());
    }

    /// Upsert replaces by id instead of appending duplicates.
    #[test]
    fn upsert_replaces_existing_entry_by_id() {
        let mut lock = sample_lock();

        upsert_entry(
            &mut lock,
            PluginLockEntry {
                id: "example.git-plugin".to_owned(),
                source: PluginSourceKind::Git,
                source_ref: "https://example.invalid/plugin.git".to_owned(),
                branch: Some("main".to_owned()),
                subdir: Some("plugins/demo".to_owned()),
                rev: Some("fedcba9876543210fedcba9876543210fedcba98".to_owned()),
                build_steps: Some("abc".to_owned()),
                source_digest: None,
                content_digest: None,
                directory: None,
                legacy_snapshot: false,
            },
        );

        assert_eq!(lock.plugins.len(), 2);
        let entry = lock
            .plugins
            .iter()
            .find(|e| e.id == "example.git-plugin")
            .unwrap();
        assert_eq!(
            entry.rev.as_deref(),
            Some("fedcba9876543210fedcba9876543210fedcba98")
        );
    }

    /// A corrupt lockfile is a hard, named error — never silently reset.
    #[test]
    fn corrupt_lockfile_is_a_named_error() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join(super::LOCKFILE_NAME), "version = [").unwrap();

        let err = read_lockfile(dir.path()).unwrap_err();

        assert!(err.contains("plugins.lock"), "{err}");
    }

    /// A lockfile from a newer format is refused, not rewritten at this one.
    #[test]
    fn a_newer_lockfile_is_refused() {
        let dir = tempfile::TempDir::new().unwrap();
        let newer = format!("version = {}\n", super::LOCKFILE_VERSION + 1);
        std::fs::write(dir.path().join(super::LOCKFILE_NAME), newer).unwrap();

        let err = read_lockfile(dir.path()).unwrap_err();

        assert!(err.contains("newer than this phux reads"), "{err}");
    }

    fn step(argv: &[&str]) -> phux_config::plugin::PluginManifestBuild {
        phux_config::plugin::PluginManifestBuild {
            platforms: None,
            command: argv.iter().map(|arg| (*arg).to_owned()).collect(),
        }
    }

    /// Same argument count. Joining on `\u{1f}` without a per-arg length
    /// still collides; the length prefix is what keeps these apart.
    #[test]
    fn build_step_hash_distinguishes_same_count_separator_splits() {
        let left = step(&["a\u{1f}b", "c"]);
        let right = step(&["a", "b\u{1f}c"]);
        assert_ne!(
            super::hash_build_steps(std::slice::from_ref(&left)).unwrap(),
            super::hash_build_steps(std::slice::from_ref(&right)).unwrap()
        );
    }

    /// `platforms = []` matches no platform. An omitted key matches every
    /// platform. The hashes record that difference.
    #[test]
    fn empty_platform_list_hashes_apart_from_omitted_platforms() {
        use phux_config::plugin::PluginManifestBuild;

        let command = vec!["sh".to_owned(), "build.sh".to_owned()];
        let absent = PluginManifestBuild {
            platforms: None,
            command: command.clone(),
        };
        let empty = PluginManifestBuild {
            platforms: Some(Vec::new()),
            command,
        };
        assert_ne!(
            super::hash_build_steps(std::slice::from_ref(&absent)).unwrap(),
            super::hash_build_steps(std::slice::from_ref(&empty)).unwrap()
        );
    }
}

#[cfg(test)]
mod frozen {
    #[test]
    fn plugins_lock() {
        phux_frozen::toml::<super::PluginLockFile>("plugins-lock").check();
    }
}
