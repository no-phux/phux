//! Serialized, recoverable config/lock pointer publication. Promoted revisions
//! are never removed: a crash can strand unreferenced code, never half-built code.
use std::io::Write as _;
use std::path::{Path, PathBuf};

use phux_config::document::ConfigDocument;
use serde::{Deserialize, Serialize};

use super::lock::{PluginLockFile, read_lockfile, write_lockfile};
use super::registry::{open_config, temp_nonce};

const JOURNAL: &str = ".publication.json";

pub(super) struct WriterGuard {
    _config_file: std::fs::File,
    _store_file: Option<std::fs::File>,
}

pub(super) fn begin(managed: bool) -> Result<WriterGuard, String> {
    let config_file = acquire_config_writer()?;
    let plugins = phux_config::plugin::installed_dir().ok_or("cannot resolve plugins directory")?;
    if let Err(err) = phux_config::production::refuse_dev_on_production_state(&plugins) {
        if managed {
            return Err(err);
        }
        return Ok(WriterGuard {
            _config_file: config_file,
            _store_file: None,
        });
    }
    let file = store_writer(&plugins)?;
    let guard = WriterGuard {
        _config_file: config_file,
        _store_file: Some(file),
    };
    Ok(guard)
}

/// Shared fence for immutable managed and built-in snapshot publication.
pub(in crate::commands) fn store_writer(plugins: &Path) -> Result<std::fs::File, String> {
    phux_config::production::refuse_dev_on_production_state(plugins)?;
    ensure_private_directory(plugins)?;
    let file = acquire(&plugins.join(".writer.lock"))?;
    // Refuse unknown future locks before touching a pending journal or config.
    read_lockfile(plugins)?;
    recover(plugins)?;
    Ok(file)
}

fn acquire_config_writer() -> Result<std::fs::File, String> {
    let config = phux_config::loader::config_path();
    phux_config::production::refuse_dev_on_production_state(&config)?;
    let parent = config.parent().ok_or("config has no parent")?;
    ensure_private_directory(parent)?;
    acquire(&parent.join(".plugin-writer.lock"))
}

/// Sync each newly created directory and its first preexisting ancestor before
/// any durable pointer/receipt can refer to files below it.
pub(in crate::commands) fn ensure_private_directory(path: &Path) -> Result<(), String> {
    let frontier = path
        .ancestors()
        .find(|parent| parent.is_dir())
        .ok_or("no existing directory ancestor")?;
    phux_plugin::paths::create_state_dir(path)
        .map_err(|err| format!("could not create {}: {err}", path.display()))?;
    let mut current = Some(path);
    while let Some(directory) = current {
        sync_directory(directory)?;
        if directory == frontier {
            return Ok(());
        }
        current = directory.parent();
    }
    Err("directory creation escaped its existing ancestor".to_owned())
}

fn acquire(path: &Path) -> Result<std::fs::File, String> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|err| err.to_string())?;
    file.lock()
        .map_err(|err| format!("could not lock plugin writer: {err}"))?;
    Ok(file)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    version: u16,
    config: PathBuf,
    config_before: String,
    config_after: String,
    lock_before: PluginLockFile,
    lock_after: PluginLockFile,
}

pub(super) fn publish(
    plugins: &Path,
    doc: ConfigDocument,
    lock: &PluginLockFile,
    lock_before: PluginLockFile,
) -> Result<(), String> {
    if !same_lock(&read_lockfile(plugins)?, &lock_before) {
        return Err(
            "plugins.lock changed during package preparation; retry without overwriting it"
                .to_owned(),
        );
    }
    let journal = Journal {
        version: 1,
        config_before: doc.original_text().to_owned(),
        config_after: doc.to_string(),
        config: doc.path().to_path_buf(),
        lock_before,
        lock_after: lock.clone(),
    };
    atomic_write(
        &plugins.join(JOURNAL),
        &serde_json::to_string(&journal).map_err(|err| err.to_string())?,
    )?;
    // A failed commit leaves the journal, preserving intent for the next writer.
    doc.commit()?;
    validate_recovery_lock(plugins, &journal, &plugins.join(JOURNAL))?;
    write_lockfile(plugins, lock)?;
    remove_journal(plugins)
}

fn recover(plugins: &Path) -> Result<(), String> {
    let path = plugins.join(JOURNAL);
    if !path.exists() {
        return Ok(());
    }
    let journal: Journal = serde_json::from_str(&read_optional(&path)?)
        .map_err(|err| format!("invalid publication journal {}: {err}", path.display()))?;
    if journal.version != 1 {
        return Err("unsupported plugin publication journal version".to_owned());
    }
    validate_recovery_lock(plugins, &journal, &path)?;
    super::install::verify_lock_revisions(plugins, &journal.lock_before, &journal.lock_after)?;
    recover_config(&journal, &path)?;
    write_lockfile(plugins, &journal.lock_after)?;
    remove_journal(plugins)
}

fn validate_recovery_lock(plugins: &Path, journal: &Journal, path: &Path) -> Result<(), String> {
    let current = read_lockfile(plugins)?;
    if !same_lock(&current, &journal.lock_before) && !same_lock(&current, &journal.lock_after) {
        return Err(format!(
            "plugin lock changed during interrupted publication; preserve {} and reconcile it before retrying",
            path.display()
        ));
    }
    Ok(())
}

fn recover_config(journal: &Journal, path: &Path) -> Result<(), String> {
    let mut doc = open_config(&journal.config)?;
    let text = doc.original_text();
    if text != journal.config_before && text != journal.config_after {
        return Err(format!(
            "config changed during interrupted plugin publication; preserve {} and reconcile it before retrying",
            path.display()
        ));
    }
    *doc = journal
        .config_after
        .parse::<toml_edit::DocumentMut>()
        .map_err(|err| err.to_string())?;
    doc.commit()
}

fn same_lock(left: &PluginLockFile, right: &PluginLockFile) -> bool {
    let mut left = left.clone();
    let mut right = right.clone();
    super::lock::mark_v1_entries(&mut left);
    super::lock::mark_v1_entries(&mut right);
    left.version = 2;
    right.version = 2;
    left.plugins.sort_by(|a, b| a.id.cmp(&b.id));
    right.plugins.sort_by(|a, b| a.id.cmp(&b.id));
    left == right
}

fn read_optional(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(format!("could not read {}: {err}", path.display())),
    }
}

fn remove_journal(plugins: &Path) -> Result<(), String> {
    std::fs::remove_file(plugins.join(JOURNAL)).map_err(|err| err.to_string())?;
    sync_directory(plugins)
}

pub(in crate::commands) fn atomic_write(path: &Path, text: &str) -> Result<(), String> {
    let parent = path.parent().ok_or("publication path has no parent")?;
    let temporary = parent.join(format!(".publish-{}-{}", std::process::id(), temp_nonce()));
    let result = write_and_rename(path, &temporary, text);
    let _ = std::fs::remove_file(&temporary);
    result
}

fn write_and_rename(path: &Path, temporary: &Path, text: &str) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(temporary).map_err(|err| err.to_string())?;
    file.write_all(text.as_bytes())
        .map_err(|err| err.to_string())?;
    file.sync_all().map_err(|err| err.to_string())?;
    std::fs::rename(temporary, path).map_err(|err| err.to_string())?;
    sync_directory(path.parent().ok_or("publication has no parent")?)
}

#[cfg(test)]
#[path = "publication_tests.rs"]
mod tests;

fn sync_directory(path: &Path) -> Result<(), String> {
    std::fs::File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|err| err.to_string())
}
