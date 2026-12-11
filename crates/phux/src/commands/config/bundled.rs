//! Compiled first-party files are materialized by the existing package store.
//! Only the built-in selector advances; old absolute paths remain immutable.
use phux_config::distro::resolve_distro_in;
use std::path::{Path, PathBuf};

const MARKER: &str = ".phux-bundled";
const FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/bundled_files.rs"));

fn data_root() -> Option<PathBuf> {
    phux_config::theme::themes_dir().and_then(|themes| themes.parent().map(Path::to_path_buf))
}

pub(super) fn ensure(dirs: &[PathBuf]) -> Result<(), String> {
    let Some(root) = data_root() else {
        return Ok(());
    };
    ensure_in(&root, dirs, env!("PHUX_VERSION_LABEL")).map(|_| ())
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
