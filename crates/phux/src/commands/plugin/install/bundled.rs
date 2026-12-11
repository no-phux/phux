//! Built-ins use the same immutable store/fence as installed packages. Only a
//! single durable selector changes; no old absolute package path is renamed.
use super::{fetch::StagingGuard, publication, state, store};
use std::path::{Path, PathBuf};

pub(super) const BUNDLE_ID: &str = "builtin.phux-bundle";
const MARKER: &str = ".phux-bundled";

pub(in crate::commands) fn materialize(
    root: &Path,
    files: &[(&str, &str)],
    version: &str,
) -> Result<PathBuf, String> {
    let _writer = publication::store_writer(&root.join("plugins"))?;
    materialize_held(root, files, version)
}

/// [`materialize`] for a caller already holding the store writer fence
/// (`phux plugin enable` takes it for the whole command; a second `flock`
/// from the same process would wait on itself).
pub(in crate::commands) fn materialize_held(
    root: &Path,
    files: &[(&str, &str)],
    version: &str,
) -> Result<PathBuf, String> {
    let plugins = root.join("plugins");
    let previous = phux_config::distro::bundled_snapshot(root).map_err(|err| err.to_string())?;
    migrate_sources(root, previous.as_deref(), files)?;
    let stamp = format!("Immutable built-in phux bundle {version}\n");
    if let Some(current) = reusable_snapshot(&plugins, previous.as_deref(), &stamp)? {
        return Ok(current);
    }
    let mut staging = StagingGuard::claim(&plugins);
    write_snapshot(staging.path(), files, &stamp)?;
    let path = staging.path().to_path_buf();
    let (revision, _) = store::publish(&plugins, BUNDLE_ID, &path, &mut staging)?;
    let relative = revision.strip_prefix(root).map_err(|err| err.to_string())?;
    publication::atomic_write(
        &root.join(phux_config::distro::BUNDLED_POINTER),
        &format!("{}\n", relative.display()),
    )?;
    Ok(revision)
}

fn reusable_snapshot(
    plugins: &Path,
    previous: Option<&Path>,
    stamp: &str,
) -> Result<Option<PathBuf>, String> {
    let Some(previous) = previous else {
        return Ok(None);
    };
    if std::fs::read_to_string(previous.join(MARKER)).map_err(|err| err.to_string())? != stamp {
        return Ok(None);
    }
    let digest = previous
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("bundle lacks content identity")?;
    store::durable_revision(plugins, previous, digest)?;
    Ok(Some(previous.to_path_buf()))
}

fn migrate_sources(
    root: &Path,
    previous: Option<&Path>,
    files: &[(&str, &str)],
) -> Result<(), String> {
    for (path, _) in files
        .iter()
        .filter(|(path, _)| path.ends_with("/phux-plugin.toml"))
    {
        let unit = Path::new(path)
            .parent()
            .ok_or("bundled manifest lacks parent")?;
        let legacy = root.join(unit);
        if legacy.join(MARKER).is_file() {
            migrate_unit(&legacy)?;
        }
        if let Some(previous) = previous {
            migrate_unit(&previous.join(unit))?;
        }
    }
    Ok(())
}

fn migrate_unit(root: &Path) -> Result<(), String> {
    if !root.join("state").exists() {
        return Ok(());
    }
    let manifest =
        phux_config::plugin::load_plugin_manifest(root).map_err(|err| err.to_string())?;
    state::migrate(root, &manifest.id)
}

fn write_snapshot(staging: &Path, files: &[(&str, &str)], stamp: &str) -> Result<(), String> {
    for (path, text) in files {
        write(&staging.join(path), text)?;
    }
    write(&staging.join(MARKER), stamp)?;
    for (path, _) in files
        .iter()
        .filter(|(path, _)| path.ends_with("/phux-plugin.toml"))
    {
        phux_config::plugin::load_plugin_manifest(&staging.join(path))
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    let parent = path.parent().ok_or("bundled file has no parent")?;
    std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    std::fs::write(path, text).map_err(|err| err.to_string())?;
    #[cfg(unix)]
    if path
        .extension()
        .is_some_and(|ext| ext == "sh" || ext == "py")
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn promoted_but_unselected_snapshot_is_safe_to_reuse_after_interruption() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let files = [("distros/starter/starter.toml", "# built-in\n")];
        let old = materialize(root, &files, "one").unwrap();
        let plugins = root.join("plugins");
        let mut staging = StagingGuard::claim(&plugins);
        write_snapshot(
            staging.path(),
            &files,
            "Immutable built-in phux bundle two\n",
        )
        .unwrap();
        let path = staging.path().to_path_buf();
        let (promoted, _) = store::publish(&plugins, BUNDLE_ID, &path, &mut staging).unwrap();
        assert_eq!(
            phux_config::distro::bundled_snapshot(root).unwrap(),
            Some(old.clone())
        );
        let recovered = materialize(root, &files, "two").unwrap();
        assert_eq!(recovered, promoted);
        assert_eq!(
            std::fs::read_to_string(old.join(MARKER)).unwrap(),
            "Immutable built-in phux bundle one\n"
        );
        assert_eq!(
            phux_config::distro::bundled_snapshot(root).unwrap(),
            Some(promoted)
        );
    }
}
