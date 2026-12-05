//! Non-destructive, restartable migration of known first-party package state.
use std::path::Path;

pub(in crate::commands) fn migrate(root: &Path, id: &str) -> Result<(), String> {
    if !matches!(id, "com.phux.demo.continuum" | "com.phux.demo.agent-tools") {
        return Ok(());
    }
    let source = root.join("state");
    if !source.exists() {
        return Ok(());
    }
    let target = phux_plugin::paths::default_plugin_state_dir(id);
    phux_plugin::paths::create_state_dir(&target).map_err(|err| err.to_string())?;
    copy_without_overwrite(&source, &target)
}

fn copy_without_overwrite(source: &Path, target: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(source).map_err(|err| err.to_string())?;
    if meta.is_dir() {
        ensure_directory(target)?;
        for entry in std::fs::read_dir(source).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            copy_without_overwrite(&entry.path(), &target.join(entry.file_name()))?;
        }
        return Ok(());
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
    phux_plugin::paths::create_state_dir(target).map_err(|err| err.to_string())
}

fn copy_file(source: &Path, target: &Path) -> Result<(), String> {
    if target.exists() {
        let meta = std::fs::symlink_metadata(target).map_err(|err| err.to_string())?;
        if meta.is_file() && std::fs::read(source).ok() == std::fs::read(target).ok() {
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
    use std::io::Write as _;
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
    let bytes = std::fs::read(source).map_err(|err| err.to_string())?;
    file.write_all(&bytes).map_err(|err| err.to_string())?;
    file.sync_all().map_err(|err| err.to_string())?;
    std::fs::hard_link(temporary, target).map_err(|err| {
        format!(
            "could not migrate {} to {} without overwrite: {err}",
            source.display(),
            target.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
