//! Immutable revision addressing. Hash source before builds and content after them.
use std::io::Read as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::fetch::{StagingGuard, promote};

pub(super) fn revision_path(plugins: &Path, id: &str, digest: &str) -> PathBuf {
    plugins
        .join("revisions")
        .join(phux_plugin::paths::identity_component(id))
        .join(digest)
}

pub(super) fn publish(
    plugins: &Path,
    id: &str,
    root: &Path,
    staging: &mut StagingGuard,
) -> Result<(PathBuf, String), String> {
    let digest = hash_tree(root)?;
    let target = revision_path(plugins, id, &digest);
    if target.exists() {
        verify(&target, &digest)?;
        return Ok((target, digest));
    }
    promote_revision(plugins, root, staging, &target)?;
    verify(&target, &digest)?;
    Ok((target, digest))
}

fn promote_revision(
    plugins: &Path,
    root: &Path,
    staging: &mut StagingGuard,
    target: &Path,
) -> Result<(), String> {
    let parent = target.parent().ok_or("revision has no parent")?;
    std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    sync_tree(root)?;
    promote(staging.path(), root, target)?;
    sync_revision_parents(parent, plugins)?;
    staging.disarm();
    Ok(())
}

fn sync_revision_parents(parent: &Path, plugins: &Path) -> Result<(), String> {
    sync_revision_parents_with(parent, plugins, sync_path)
}

fn sync_revision_parents_with(
    parent: &Path,
    plugins: &Path,
    mut sync: impl FnMut(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let mut current = Some(parent);
    while let Some(path) = current {
        sync(path)?;
        if path == plugins {
            return Ok(());
        }
        current = path.parent();
    }
    Err("revision was not under the managed store".to_owned())
}

fn sync_tree(root: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(root).map_err(|err| err.to_string())? {
        let path = entry.map_err(|err| err.to_string())?.path();
        if path.is_dir() {
            sync_tree(&path)?;
        } else {
            sync_path(&path)?;
        }
    }
    sync_path(root)
}

fn sync_path(path: &Path) -> Result<(), String> {
    std::fs::File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|err| err.to_string())
}

pub(super) fn verify(root: &Path, expected: &str) -> Result<(), String> {
    let actual = hash_tree(root)?;
    if actual != expected {
        return Err(format!(
            "content digest mismatch at {}: expected {expected}, found {actual}; retained files were not changed",
            root.display()
        ));
    }
    Ok(())
}

/// SHA-256 over sorted, length-framed relative names, entry kinds, executable
/// bits and file bytes. Timestamps, inode numbers and traversal order are absent.
/// Symlinks and special files are refused, including build-created entries.
pub(super) fn hash_tree(root: &Path) -> Result<String, String> {
    let mut hash = Sha256::new();
    hash.update(b"phux-package-tree-v1\0");
    hash_directory(root, root, &mut hash)?;
    Ok(crate::commands::update::apply::hex_lower(&hash.finalize()))
}

fn hash_directory(root: &Path, directory: &Path, hash: &mut Sha256) -> Result<(), String> {
    let mut entries = std::fs::read_dir(directory)
        .map_err(|err| format!("could not hash {}: {err}", directory.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| err.to_string())?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        hash_entry(root, &entry.path(), hash)?;
    }
    Ok(())
}

fn hash_entry(root: &Path, path: &Path, hash: &mut Sha256) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|err| err.to_string())?;
    let relative = path.strip_prefix(root).map_err(|err| err.to_string())?;
    frame(hash, relative.as_os_str().as_encoded_bytes());
    if meta.is_dir() {
        hash.update(b"d");
        return hash_directory(root, path, hash);
    }
    if !meta.is_file() {
        return Err(format!(
            "{} is not a regular file or directory; packages must be self-contained",
            path.display()
        ));
    }
    hash.update(b"f");
    hash.update(executable_mode(&meta).to_le_bytes());
    hash.update(meta.len().to_le_bytes());
    let mut file = std::fs::File::open(path)
        .map_err(|err| format!("could not read {}: {err}", path.display()))?;
    let mut buffer = [0_u8; 8192];
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|err| format!("could not read {}: {err}", path.display()))?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(())
}

fn frame(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

#[cfg(unix)]
fn executable_mode(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    meta.permissions().mode() & 0o111
}
#[cfg(not(unix))]
fn executable_mode(_: &std::fs::Metadata) -> u32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_revision_ancestor_is_synced_before_publication_can_complete() {
        let plugins = Path::new("data/phux/plugins");
        let parent = plugins.join("revisions/id-61");
        let mut observed = Vec::new();
        sync_revision_parents_with(&parent, plugins, |path| {
            observed.push(path.to_path_buf());
            Ok(())
        })
        .unwrap();
        assert_eq!(
            observed,
            [
                parent.clone(),
                plugins.join("revisions"),
                plugins.to_path_buf()
            ]
        );
        let mut failed = Vec::new();
        let error = sync_revision_parents_with(&parent, plugins, |path| {
            failed.push(path.to_path_buf());
            if path == plugins.join("revisions") {
                return Err("injected fsync failure".to_owned());
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error, "injected fsync failure");
        assert_eq!(failed, [parent, plugins.join("revisions")]);
    }

    #[test]
    fn digest_ignores_timestamp_but_not_names_or_content() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a");
        std::fs::write(&path, "one").unwrap();
        let before = hash_tree(tmp.path()).unwrap();
        std::fs::write(&path, "one").unwrap();
        assert_eq!(before, hash_tree(tmp.path()).unwrap());
        std::fs::rename(&path, tmp.path().join("b")).unwrap();
        assert_ne!(before, hash_tree(tmp.path()).unwrap());
    }
    #[test]
    fn identity_does_not_fold_case_or_punctuation() {
        let root = Path::new("packages");
        assert_ne!(
            revision_path(root, "a:b", "digest"),
            revision_path(root, "a-b", "digest")
        );
        assert_ne!(
            revision_path(root, "A", "digest"),
            revision_path(root, "a", "digest")
        );
    }
}
