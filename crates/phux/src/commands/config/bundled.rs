//! Compiled first-party files are materialized by the existing package store.
//! Only the built-in selector advances; old absolute paths remain immutable.
use phux_config::distro::resolve_distro_in;
use phux_protocol::v2::host::open::Opens;
use std::path::{Path, PathBuf};

const MARKER: &str = ".phux-bundled";
const FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/bundled_files.rs"));

pub(super) fn ensure(dirs: &[PathBuf]) -> Result<(), String> {
    let Some(root) = phux_config::data_root() else {
        return Ok(());
    };
    ensure_in(&root, dirs, phux_config::build_name::label()).map(|_| ())
}

/// Materialize the bundle when `[builtin-plugins]` switches any plugin on,
/// so the config loader finds the snapshot those entries point into. Unlike
/// [`ensure`], a checkout's distros do not stand in for it: built-ins load
/// only from the immutable snapshot. Returns whether the selected snapshot
/// changed, so a config loaded before it should be loaded again.
///
/// # Errors
///
/// The package store refused the publication (a newer lock, I/O).
pub(crate) fn ensure_builtins(config: &phux_config::Config) -> Result<bool, String> {
    publish_builtins(config, false)
}

/// Publish the snapshot switched-on `[builtin-plugins]` load from (a fresh
/// install or an upgrade), and `reload` the config when it changed. A failed
/// publication is a warning: the server still starts, without them.
///
/// # Errors
///
/// Whatever `reload` returns.
pub(crate) fn with_builtins<E>(
    config: phux_config::Config,
    reload: impl FnOnce() -> Result<phux_config::Config, E>,
) -> Result<phux_config::Config, E> {
    match ensure_builtins(&config) {
        Ok(true) => reload(),
        Ok(false) => Ok(config),
        Err(err) => {
            tracing::warn!(error = %err, "built-in plugins: bundled snapshot not published");
            Ok(config)
        }
    }
}

/// [`ensure_builtins`] for a caller already holding the plugin store's
/// writer fence (`phux plugin enable`).
///
/// # Errors
///
/// As [`ensure_builtins`].
pub(crate) fn ensure_builtins_held(config: &phux_config::Config) -> Result<bool, String> {
    publish_builtins(config, true)
}

fn publish_builtins(config: &phux_config::Config, held: bool) -> Result<bool, String> {
    use crate::commands::plugin::install::bundled::{materialize, materialize_held};
    if phux_config::plugin::builtin::enabled(config).is_empty() {
        return Ok(false);
    }
    let Some(root) = phux_config::plugin::builtin::root() else {
        return Ok(false);
    };
    // The fence is that of the installed packages.
    let held = held && phux_config::data_root().as_ref() == Some(&root);
    let before = phux_config::distro::bundled_snapshot(&root).ok().flatten();
    let version = phux_config::build_name::label();
    let after = if held {
        phux_config::production::refuse_dev_on_production_state(&root.join("plugins"))?;
        materialize_held(&root, FILES, version)?
    } else {
        materialize(&root, FILES, version)?
    };
    Ok(before.as_deref() != Some(after.as_path()))
}

fn ensure_in(root: &Path, dirs: &[PathBuf], version: &str) -> Result<Option<PathBuf>, String> {
    let ours = root.join("distros/starter").join(MARKER).is_file()
        || root.join("distros/crew").join(MARKER).is_file()
        || root.join(phux_config::distro::BUNDLED_POINTER).exists();
    if !ours && resolve_distro_in("starter", dirs).is_ok() {
        return Ok(None);
    }
    crate::commands::plugin::install::bundled::materialize(root, FILES, version).map(Some)
}

/// The built-in plugin that opens something, going by its manifest here.
pub(crate) fn builtin_that_opens(is_it: impl Fn(&Opens) -> bool) -> Option<&'static str> {
    #[derive(serde::Deserialize)]
    struct Manifest {
        #[serde(default)]
        creators: Vec<Creator>,
    }
    #[derive(serde::Deserialize)]
    struct Creator {
        #[serde(default)]
        opens: Vec<Opens>,
    }
    let mut names = phux_config::plugin::builtin::BUILTIN_PLUGINS
        .iter()
        .copied();
    names.find(|name| {
        let path = format!("plugins/{name}/phux-plugin.toml");
        let manifest = FILES.iter().find(|(file, _)| *file == path);
        let read = manifest.and_then(|(_, text)| toml::from_str::<Manifest>(text).ok());
        let creators = read.into_iter().flat_map(|read| read.creators);
        creators
            .flat_map(|creator| creator.opens)
            .any(|opens| is_it(&opens))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> PathBuf {
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..")
    }
    fn unit(path: &str) -> &str {
        let end = path
            .match_indices('/')
            .nth(1)
            .map_or(path.len(), |(at, _)| at);
        &path[..end]
    }
    #[test]
    fn bundle_lists_every_file() {
        fn walk(repo: &Path, dir: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if name.starts_with('.') || name == "__pycache__" || name.starts_with("test_") {
                    continue;
                }
                if path.is_dir() {
                    walk(repo, &path, out);
                } else {
                    out.push(
                        path.strip_prefix(repo)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        let mut units: Vec<&str> = FILES.iter().map(|(path, _)| unit(path)).collect();
        units.dedup();
        let mut on_disk = Vec::new();
        for unit in units {
            walk(&repo(), &repo().join(unit), &mut on_disk);
        }
        on_disk.sort();
        let mut embedded: Vec<String> = FILES.iter().map(|(path, _)| (*path).to_owned()).collect();
        embedded.sort();
        assert_eq!(embedded, on_disk);
    }

    #[test]
    fn refresh_changes_only_the_selector_and_keeps_legacy_absolute_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("phux");
        let dirs = vec![root.join("distros")];
        let old = ensure_in(&root, &dirs, "1.0.0").unwrap().unwrap();
        let absolute = old.join("distros/starter/starter.toml");
        let bytes = std::fs::read(&absolute).unwrap();
        std::fs::write(old.join("unknown-user-data"), "keep").unwrap();
        let new = ensure_in(&root, &dirs, "1.0.1").unwrap().unwrap();
        assert_ne!(old, new);
        assert_eq!(std::fs::read(&absolute).unwrap(), bytes);
        assert_eq!(
            std::fs::read_to_string(old.join("unknown-user-data")).unwrap(),
            "keep"
        );
        assert!(new.join("plugins/agent-tools/phux-plugin.toml").is_file());
        assert!(
            new.join("distros/starter/../../plugins/continuum/phux-plugin.toml")
                .is_file()
        );
        let selected = resolve_distro_in("starter", &dirs).unwrap();
        assert_eq!(
            selected,
            new.join("distros/starter/starter.toml")
                .canonicalize()
                .unwrap()
        );
    }

    #[test]
    fn running_child_keeps_its_absolute_plugin_root_across_refresh() {
        use std::io::{BufRead as _, Write as _};
        use std::process::{Command, Stdio};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("phux");
        let old = ensure_in(&root, &[], "old-version").unwrap().unwrap();
        let mut child = Command::new("sh")
            .args([
                "-c",
                "while IFS= read -r line; do cat \"$PHUX_PLUGIN_ROOT/.phux-bundled\"; done",
            ])
            .env("PHUX_PLUGIN_ROOT", &old)
            .current_dir(&old)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut input = child.stdin.take().unwrap();
        let mut output = std::io::BufReader::new(child.stdout.take().unwrap());
        writeln!(input, "before").unwrap();
        let mut before = String::new();
        output.read_line(&mut before).unwrap();
        let new = ensure_in(&root, &[], "new-version").unwrap().unwrap();
        writeln!(input, "after").unwrap();
        let mut after = String::new();
        output.read_line(&mut after).unwrap();
        drop(input);
        let status = child.wait().unwrap();
        assert!(status.success(), "child {pid}");
        assert_ne!(old, new);
        assert!(before.contains("old-version"));
        assert_eq!(
            after, before,
            "absolute imports must not switch under a running child"
        );
    }

    #[test]
    fn unmarked_user_copy_and_checkout_are_never_rewritten() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("phux");
        let dirs = vec![root.join("distros"), repo().join("distros")];
        assert!(ensure_in(&root, &dirs, "1.0.0").unwrap().is_none());
        assert!(!root.exists());
        let starter = root.join("distros/starter");
        std::fs::create_dir_all(&starter).unwrap();
        std::fs::write(starter.join("starter.toml"), "# mine\n").unwrap();
        assert!(ensure_in(&root, &dirs, "1.0.1").unwrap().is_none());
        assert_eq!(
            std::fs::read_to_string(starter.join("starter.toml")).unwrap(),
            "# mine\n"
        );
    }

    #[test]
    fn legacy_crew_marker_refreshes_bundle_without_relisting_crew() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let legacy = root.join("distros/crew");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join(MARKER), "old").unwrap();
        let layer = legacy.join("crew.toml");
        std::fs::write(&layer, "# legacy selection\n").unwrap();
        let dirs = [root.join("distros"), repo().join("distros")];

        let current = ensure_in(root, &dirs, "1.0.0").unwrap().unwrap();
        assert!(!current.join("distros/crew").exists());
        let distros = phux_config::distro::list_distros_in(&dirs).unwrap();
        assert!(distros.iter().any(|distro| distro.name == "starter"));
        assert!(distros.iter().all(|distro| distro.name != "crew"));
        assert!(resolve_distro_in("crew", &dirs).is_err());
        assert_eq!(
            resolve_distro_in(layer.to_str().unwrap(), &dirs).unwrap(),
            layer.canonicalize().unwrap()
        );
    }

    #[test]
    fn future_lock_blocks_bundled_publication_without_mutation() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir(root.join("plugins")).unwrap();
        std::fs::write(root.join("plugins/plugins.lock"), "version = 999\n").unwrap();
        assert!(
            ensure_in(root, &[], "new")
                .unwrap_err()
                .contains("newer than")
        );
        assert!(!root.join(phux_config::distro::BUNDLED_POINTER).exists());
        assert_eq!(
            std::fs::read_to_string(root.join("plugins/plugins.lock")).unwrap(),
            "version = 999\n"
        );
    }

    #[test]
    fn every_builtin_plugin_is_bundled() {
        for name in phux_config::plugin::builtin::BUILTIN_PLUGINS {
            let manifest = format!("plugins/{name}/phux-plugin.toml");
            assert!(
                FILES.iter().any(|(path, _)| *path == manifest),
                "{manifest} is not in build.rs BUNDLED_UNITS"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn scripts_are_executable() {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let snapshot = ensure_in(tmp.path(), &[], "1.0.0").unwrap().unwrap();
        let mode =
            std::fs::metadata(snapshot.join("plugins/agent-tools/scripts/phux-agent-wrap.sh"))
                .unwrap()
                .permissions()
                .mode();
        assert_eq!(mode & 0o111, 0o111);
    }
}
