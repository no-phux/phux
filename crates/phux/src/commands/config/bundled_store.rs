//! Recoverable bundled-directory replacement. Old trees (including unknown
//! user files) are retained; staged trees become visible only when complete.
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

const JOURNAL: &str = ".bundled-publication.json";

pub(super) fn begin(root: &Path) -> Result<std::fs::File, String> {
    phux_config::production::refuse_dev_on_production_state(root)?;
    std::fs::create_dir_all(root).map_err(|err| err.to_string())?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join(".bundled-writer.lock"))
        .map_err(|err| err.to_string())?;
    file.lock().map_err(|err| err.to_string())?;
    recover(root)?;
    Ok(file)
}

pub(super) fn migrate_legacy(dir: &Path) -> Result<(), String> {
    if !dir.join("state").exists() {
        return Ok(());
    }
    let manifest = phux_config::plugin::load_plugin_manifest(dir).map_err(|err| {
        format!(
            "could not migrate bundled state at {}: {err}",
            dir.display()
        )
    })?;
    crate::commands::plugin::state::migrate(dir, &manifest.id)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    version: u16,
    target: PathBuf,
    staging: PathBuf,
    retained: PathBuf,
    stamp: String,
}

pub(super) fn publish(
    root: &Path,
    target: &Path,
    staging: &Path,
    stamp: &str,
) -> Result<(), String> {
    let retained =
        root.join("bundled-retained")
            .join(format!("revision-{}-{}", std::process::id(), nonce()));
    let transaction = Replacement {
        version: 1,
        target: relative(root, target)?,
        staging: relative(root, staging)?,
        retained: relative(root, &retained)?,
        stamp: stamp.to_owned(),
    };
    super::sync_tree(staging)?;
    crate::commands::plugin::publication::atomic_write(
        &root.join(JOURNAL),
        &serde_json::to_string(&transaction).map_err(|err| err.to_string())?,
    )?;
    apply(root, &transaction)
}

fn recover(root: &Path) -> Result<(), String> {
    let path = root.join(JOURNAL);
    if !path.exists() {
        return Ok(());
    }
    let transaction: Replacement =
        serde_json::from_str(&std::fs::read_to_string(&path).map_err(|err| err.to_string())?)
            .map_err(|err| format!("invalid bundled journal {}: {err}", path.display()))?;
    apply(root, &transaction)
}

fn apply(root: &Path, transaction: &Replacement) -> Result<(), String> {
    if transaction.version != 1 {
        return Err("unsupported bundled publication journal".to_owned());
    }
    let target = safe_join(root, &transaction.target)?;
    let staging = safe_join(root, &transaction.staging)?;
    let retained = safe_join(root, &transaction.retained)?;
    promote_pending(&target, &staging, &retained, &transaction.stamp)?;
    finish_publication(root, &target, &retained, &transaction.stamp)
}

fn finish_publication(
    root: &Path,
    target: &Path,
    retained: &Path,
    stamp: &str,
) -> Result<(), String> {
    verify_stamp(target, stamp)?;
    sync_parent(target)?;
    if retained.exists() {
        sync_parent(retained)?;
    }
    sync_directory(root)?;
    std::fs::remove_file(root.join(JOURNAL)).map_err(|err| err.to_string())?;
    sync_directory(root)
}

fn promote_pending(
    target: &Path,
    staging: &Path,
    retained: &Path,
    stamp: &str,
) -> Result<(), String> {
    if !staging.exists() {
        return Ok(());
    }
    verify_stamp(staging, stamp)?;
    retire_previous(target, retained)?;
    std::fs::create_dir_all(target.parent().ok_or("bundle has no parent")?)
        .map_err(|err| err.to_string())?;
    std::fs::rename(staging, target).map_err(|err| err.to_string())
}

fn sync_parent(path: &Path) -> Result<(), String> {
    sync_directory(path.parent().ok_or("bundle path has no parent")?)
}

fn retire_previous(target: &Path, retained: &Path) -> Result<(), String> {
    if !target.exists() {
        return Ok(());
    }
    if retained.exists() {
        return Err(format!(
            "bundled publication conflict at {}; previous tree retained at {}",
            target.display(),
            retained.display()
        ));
    }
    std::fs::create_dir_all(retained.parent().ok_or("retained path has no parent")?)
        .map_err(|err| err.to_string())?;
    std::fs::rename(target, retained).map_err(|err| err.to_string())
}

fn verify_stamp(dir: &Path, expected: &str) -> Result<(), String> {
    let actual = std::fs::read_to_string(dir.join(super::MARKER)).map_err(|err| err.to_string())?;
    if actual != expected {
        return Err(format!(
            "bundled publication conflict at {}; journal retained",
            dir.display()
        ));
    }
    Ok(())
}

fn sync_directory(path: &Path) -> Result<(), String> {
    std::fs::File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|err| err.to_string())
}

fn relative(root: &Path, path: &Path) -> Result<PathBuf, String> {
    path.strip_prefix(root)
        .map(Path::to_path_buf)
        .map_err(|err| err.to_string())
}
fn safe_join(root: &Path, path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty()
        || !path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err("invalid bundled journal path".to_owned());
    }
    Ok(root.join(path))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_replacement_cut_recovers_and_retains_unknown_data() {
        for cut in 0..3 {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            let target = root.join("plugins/demo");
            let staging = root.join(".staged");
            let retained = root.join("retained");
            std::fs::create_dir_all(&target).unwrap();
            std::fs::create_dir(&staging).unwrap();
            std::fs::write(target.join("unknown"), "keep").unwrap();
            std::fs::write(staging.join(super::super::MARKER), "new").unwrap();
            let transaction = Replacement {
                version: 1,
                target: PathBuf::from("plugins/demo"),
                staging: PathBuf::from(".staged"),
                retained: PathBuf::from("retained"),
                stamp: "new".to_owned(),
            };
            std::fs::write(
                root.join(JOURNAL),
                serde_json::to_string(&transaction).unwrap(),
            )
            .unwrap();
            if cut >= 1 {
                std::fs::rename(&target, &retained).unwrap();
            }
            if cut >= 2 {
                std::fs::rename(&staging, &target).unwrap();
            }
            recover(root).unwrap();
            assert_eq!(
                std::fs::read_to_string(retained.join("unknown")).unwrap(),
                "keep"
            );
            assert_eq!(
                std::fs::read_to_string(target.join(super::super::MARKER)).unwrap(),
                "new"
            );
            assert!(!root.join(JOURNAL).exists());
        }
    }
}

pub(super) fn nonce() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos())
}
