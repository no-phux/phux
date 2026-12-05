//! Non-destructive, restartable migration of known first-party package state.
use std::path::Path;

pub(in crate::commands) fn migrate(root: &Path, id: &str) -> Result<(), String> {
    if !matches!(id, "com.phux.demo.continuum" | "com.phux.demo.agent-tools") {
        return Ok(());
    }
    let source = root.join("state");
    match std::fs::symlink_metadata(&source) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(format!(
                "could not inspect legacy state {}: {err}",
                source.display()
            ));
        }
    }
    let target = phux_plugin::paths::default_plugin_state_dir(id);
    migrate_into(&source, &target, id, &phux_config::instance::state_dir())
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CompletedMigration {
    version: u16,
    plugin_id: String,
    source_digest: String,
    source: std::path::PathBuf,
}

fn migrate_into(source: &Path, target: &Path, id: &str, state_root: &Path) -> Result<(), String> {
    let digest = legacy_digest(source)?;
    let receipts = target.join(".phux-legacy-migrations");
    let receipt = receipts.join(format!("{digest}.json"));
    ensure_directory(target)?;
    ensure_directory(&receipts)?;
    if migration_completed(&receipt, id, &digest)? {
        return Ok(());
    }
    migrate_payload(source, target, &digest, state_root)?;
    record_completion(source, id, digest, &receipts, &receipt)?;
    sync_ancestors(&receipts, state_root)
}

fn legacy_digest(source: &Path) -> Result<String, String> {
    let metadata = std::fs::symlink_metadata(source).map_err(|err| err.to_string())?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(format!(
            "legacy state {} is not a plain directory; source retained",
            source.display()
        ));
    }
    let reserved = source.join(".phux-legacy-migrations");
    if reserved.exists() {
        return Err(format!(
            "reserved migration evidence conflict at {}; source retained",
            reserved.display()
        ));
    }
    super::install::hash_local_tree(source)
        .map_err(|err| format!("could not read legacy state {}: {err}", source.display()))
}

fn migrate_payload(
    source: &Path,
    target: &Path,
    digest: &str,
    state_root: &Path,
) -> Result<(), String> {
    copy_without_overwrite(source, target)?;
    if legacy_digest(source)? != digest {
        return Err(format!(
            "legacy state changed during migration at {}; source and partial copy retained",
            source.display()
        ));
    }
    sync_ancestors(target, state_root)
}

fn migration_completed(receipt: &Path, id: &str, digest: &str) -> Result<bool, String> {
    let text = match std::fs::read_to_string(receipt) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => {
            return Err(format!(
                "could not read migration receipt {}: {err}",
                receipt.display()
            ));
        }
    };
    let completed: CompletedMigration = serde_json::from_str(&text)
        .map_err(|err| format!("invalid migration receipt {}: {err}", receipt.display()))?;
    if completed.version != 1 || completed.plugin_id != id || completed.source_digest != digest {
        return Err(format!(
            "migration receipt identity mismatch at {}",
            receipt.display()
        ));
    }
    Ok(true)
}

fn record_completion(
    source: &Path,
    id: &str,
    digest: String,
    receipts: &Path,
    receipt: &Path,
) -> Result<(), String> {
    ensure_directory(receipts)?;
    let completed = CompletedMigration {
        version: 1,
        plugin_id: id.to_owned(),
        source_digest: digest,
        source: source.canonicalize().map_err(|err| err.to_string())?,
    };
    super::publication::atomic_write(
        receipt,
        &serde_json::to_string(&completed).map_err(|err| err.to_string())?,
    )
}

fn sync_ancestors(target: &Path, state_root: &Path) -> Result<(), String> {
    let boundary = state_root.parent().unwrap_or(state_root);
    let mut current = Some(target);
    while let Some(path) = current {
        sync_directory(path)?;
        if path == boundary {
            return Ok(());
        }
        current = path.parent();
    }
    Err("migration target was outside its state root".to_owned())
}

fn sync_directory(path: &Path) -> Result<(), String> {
    std::fs::File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|err| format!("could not sync {}: {err}", path.display()))
}

fn copy_without_overwrite(source: &Path, target: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(source).map_err(|err| err.to_string())?;
    if meta.is_dir() {
        ensure_directory(target)?;
        for entry in std::fs::read_dir(source).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            copy_without_overwrite(&entry.path(), &target.join(entry.file_name()))?;
        }
        return sync_directory(target);
    }
    if !meta.is_file() {
        return Err(format!(
            "refusing to migrate non-regular legacy state {}; source retained",
            source.display()
        ));
    }
    copy_file(source, target)
}

fn ensure_directory(target: &Path) -> Result<(), String> {
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(format!(
                "legacy state conflict at {}; source retained",
                target.display()
            ));
        }
        return Ok(());
    }
    super::publication::ensure_private_directory(target)
}

fn copy_file(source: &Path, target: &Path) -> Result<(), String> {
    if target.exists() {
        let meta = std::fs::symlink_metadata(target).map_err(|err| err.to_string())?;
        if meta.is_file() && files_identical(source, target)? {
            return Ok(());
        }
        return Err(format!(
            "legacy state conflict: {} differs from {}; neither was overwritten",
            source.display(),
            target.display()
        ));
    }
    // Atomic hard-link promotion of a private temp copy: never replace an
    // existing destination, including one another process just created.
    let temporary = target.with_extension(format!(
        "migrating-{}-{}",
        std::process::id(),
        super::registry::temp_nonce()
    ));
    let result = copy_and_link(source, target, &temporary);
    let _ = std::fs::remove_file(&temporary);
    result
}

fn copy_and_link(source: &Path, target: &Path, temporary: &Path) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary)
        .map_err(|err| err.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|err| err.to_string())?;
    }
    let mut input = std::fs::File::open(source).map_err(|err| err.to_string())?;
    std::io::copy(&mut input, &mut file).map_err(|err| err.to_string())?;
    file.sync_all().map_err(|err| err.to_string())?;
    std::fs::hard_link(temporary, target).map_err(|err| {
        format!(
            "could not migrate {} to {} without overwrite: {err}",
            source.display(),
            target.display()
        )
    })?;
    sync_directory(target.parent().ok_or("state target has no parent")?)
}

fn files_identical(source: &Path, target: &Path) -> Result<bool, String> {
    use std::io::Read as _;
    let mut left = std::fs::File::open(source)
        .map_err(|err| format!("could not read {}: {err}", source.display()))?;
    let mut right = std::fs::File::open(target)
        .map_err(|err| format!("could not read {}: {err}", target.display()))?;
    if left.metadata().map_err(|err| err.to_string())?.len()
        != right.metadata().map_err(|err| err.to_string())?.len()
    {
        return Ok(false);
    }
    let mut a = [0_u8; 8192];
    let mut b = [0_u8; 8192];
    loop {
        let count = left.read(&mut a).map_err(|err| err.to_string())?;
        if count == 0 {
            return Ok(true);
        }
        right
            .read_exact(&mut b[..count])
            .map_err(|err| err.to_string())?;
        if a[..count] != b[..count] {
            return Ok(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completed_migration_does_not_replay_stale_source_over_evolved_state() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("legacy");
        let target = tmp.path().join("persistent");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("archive"), "legacy").unwrap();
        migrate_into(&source, &target, "example", tmp.path()).unwrap();
        std::fs::write(target.join("archive"), "evolved").unwrap();
        migrate_into(&source, &target, "example", tmp.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(target.join("archive")).unwrap(),
            "evolved"
        );
        assert_eq!(
            std::fs::read_to_string(source.join("archive")).unwrap(),
            "legacy"
        );
        std::fs::write(source.join("archive"), "different source").unwrap();
        assert!(
            migrate_into(&source, &target, "example", tmp.path())
                .unwrap_err()
                .contains("conflict")
        );
    }

    #[test]
    fn interrupted_copy_without_receipt_resumes_before_recording_completion() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("legacy");
        let target = tmp.path().join("persistent");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(&target).unwrap();
        std::fs::write(source.join("a"), "a").unwrap();
        std::fs::write(source.join("b"), "b").unwrap();
        std::fs::write(target.join("a"), "a").unwrap();
        migrate_into(&source, &target, "example", tmp.path()).unwrap();
        assert_eq!(std::fs::read_to_string(target.join("b")).unwrap(), "b");
        assert_eq!(
            std::fs::read_dir(target.join(".phux-legacy-migrations"))
                .unwrap()
                .count(),
            1
        );
    }

    #[cfg(unix)]
    #[test]
    fn two_unreadable_files_are_not_equal() {
        use std::os::unix::fs::PermissionsExt as _;
        let uid = std::process::Command::new("id").arg("-u").output().unwrap();
        if uid.stdout == b"0\n" {
            return;
        } // Root bypasses mode bits; run the non-root gate.
        let tmp = tempfile::tempdir().unwrap();
        let left = tmp.path().join("left");
        let right = tmp.path().join("right");
        std::fs::write(&left, "left").unwrap();
        std::fs::write(&right, "else").unwrap();
        std::fs::set_permissions(&left, std::fs::Permissions::from_mode(0o0)).unwrap();
        std::fs::set_permissions(&right, std::fs::Permissions::from_mode(0o0)).unwrap();
        let err = files_identical(&left, &right).unwrap_err();
        assert!(
            err.contains("could not read") && err.contains("left"),
            "{err}"
        );
    }

    #[test]
    fn repeated_copy_is_safe_and_conflicts_keep_both() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("old");
        let target = tmp.path().join("new");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("archive"), "old").unwrap();
        copy_without_overwrite(&source, &target).unwrap();
        copy_without_overwrite(&source, &target).unwrap();
        std::fs::write(target.join("archive"), "new").unwrap();
        assert!(
            copy_without_overwrite(&source, &target)
                .unwrap_err()
                .contains("conflict")
        );
        assert_eq!(
            std::fs::read_to_string(source.join("archive")).unwrap(),
            "old"
        );
        assert_eq!(
            std::fs::read_to_string(target.join("archive")).unwrap(),
            "new"
        );
    }
}
