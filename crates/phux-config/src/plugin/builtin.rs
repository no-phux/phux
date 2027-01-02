//! Built-in plugins: first-party plugins compiled into the `phux` binary and
//! switched on or off by short name under `[builtin-plugins]`.
//!
//! The binary materializes its bundle into an immutable snapshot under
//! [`root`] (`distro::bundled_snapshot`). [`apply`] turns every enabled
//! name into an ordinary `[[plugins]]` entry pointing into that snapshot, so
//! every consumer that reads `Config::plugins` (server, TUI, MCP, CLI) sees
//! the plugin without knowing it is built in.

use std::path::{Path, PathBuf};

use super::{PluginConfigEntry, load_plugin_manifest, resolve_manifest_path};
use crate::Config;
use crate::data_root;
use crate::instance::{BuildKind, DEV_PROFILE, build_kind};

/// Every built-in plugin, by its `[builtin-plugins]` name. Each one ships as
/// `plugins/<name>/phux-plugin.toml` inside the bundled snapshot, and the
/// shipped defaults list each one with its default.
pub const BUILTIN_PLUGINS: &[&str] = &[
    "agent-stats",
    "agent-tools",
    "browser",
    "continuum",
    "host-stats",
    "teleport",
    "usage",
];

/// Whether `name` is a built-in plugin phux ships.
#[must_use]
pub fn is_builtin(name: &str) -> bool {
    BUILTIN_PLUGINS.contains(&name)
}

/// The names `[builtin-plugins]` switches on that phux ships, in
/// [`BUILTIN_PLUGINS`] order.
#[must_use]
pub fn enabled(cfg: &Config) -> Vec<&'static str> {
    BUILTIN_PLUGINS
        .iter()
        .copied()
        .filter(|name| cfg.builtin_plugins.get(*name).copied().unwrap_or(false))
        .collect()
}

/// Names set under `[builtin-plugins]` that phux does not ship. They do
/// nothing; `phux config check` names them.
pub fn unknown(cfg: &Config) -> impl Iterator<Item = &str> {
    cfg.builtin_plugins
        .keys()
        .map(String::as_str)
        .filter(|name| !is_builtin(name))
}

/// Where the snapshot of what comes with this phux is: the data root, or its
/// `phux-dev` sibling for a development build, which writes nothing beside what
/// an installed phux has.
#[must_use]
pub fn root() -> Option<PathBuf> {
    let root = data_root()?;
    if build_kind() != BuildKind::Dev {
        return Some(root);
    }
    Some(root.with_file_name(format!("phux-{DEV_PROFILE}")))
}

/// The manifest built-in `name` loads from, inside `snapshot`.
#[must_use]
pub fn manifest_in(snapshot: &Path, name: &str) -> PathBuf {
    snapshot.join("plugins").join(name).join("phux-plugin.toml")
}

/// The built-in name whose current manifest is `manifest_path`, if it is one.
#[must_use]
pub fn name_of(manifest_path: &Path) -> Option<&'static str> {
    let snapshot = crate::distro::bundled_snapshot(&root()?).ok()??;
    BUILTIN_PLUGINS
        .iter()
        .copied()
        .find(|name| manifest_in(&snapshot, name) == manifest_path)
}

/// Append an entry for every enabled built-in plugin to `cfg.plugins`, after
/// the user's own, from the current bundled snapshot under [`root`].
///
/// A built-in whose plugin id an entry already claims (a distro or the
/// person listed the same plugin) is skipped: the catalog refuses two
/// entries with one id, and the person's own entry wins. With no snapshot
/// yet, nothing is added.
pub fn apply(cfg: &mut Config, config_path: &Path) {
    if enabled(cfg).is_empty() {
        return;
    }
    let snapshot = match root().map(|root| crate::distro::bundled_snapshot(&root)) {
        Some(Ok(Some(snapshot))) => snapshot,
        Some(Err(err)) => {
            tracing::warn!(error = %err, "built-in plugins skipped: bundled snapshot unreadable");
            return;
        }
        _ => {
            tracing::debug!("built-in plugins skipped: no bundled snapshot yet");
            return;
        }
    };
    apply_from(cfg, config_path, &snapshot);
}

/// [`apply`] against an explicit snapshot directory.
pub fn apply_from(cfg: &mut Config, config_path: &Path, snapshot: &Path) {
    let names = enabled(cfg);
    if names.is_empty() {
        return;
    }
    let claimed = claimed_ids(&cfg.plugins, config_path);
    for name in names {
        let manifest = manifest_in(snapshot, name);
        let id = match load_plugin_manifest(&manifest) {
            Ok(loaded) => loaded.id,
            Err(err) => {
                tracing::warn!(plugin = name, error = %err, "built-in plugin skipped");
                continue;
            }
        };
        if claimed.contains(&id) {
            tracing::debug!(plugin = name, id = %id, "built-in plugin already listed");
            continue;
        }
        cfg.plugins.push(PluginConfigEntry {
            manifest,
            enabled: true,
        });
    }
}

/// Plugin ids the configured entries already name, enabled or not.
fn claimed_ids(entries: &[PluginConfigEntry], config_path: &Path) -> Vec<String> {
    entries
        .iter()
        .filter_map(|entry| {
            load_plugin_manifest(&resolve_manifest_path(&entry.manifest, config_path))
                .ok()
                .map(|manifest| manifest.id)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn repo() -> Result<PathBuf, &'static str> {
        let crate_dir =
            std::env::var_os("CARGO_MANIFEST_DIR").ok_or("cargo sets CARGO_MANIFEST_DIR")?;
        Ok(PathBuf::from(crate_dir).join("../.."))
    }

    fn config(user: &str) -> Result<Config, crate::ConfigError> {
        crate::parse_with_defaults(user, Path::new("/nowhere/config.toml"))
    }

    #[test]
    fn shipped_defaults_list_every_builtin_and_only_builtins() -> TestResult {
        let cfg = config("")?;
        let names: Vec<&str> = cfg.builtin_plugins.keys().map(String::as_str).collect();
        let mut expected = BUILTIN_PLUGINS.to_vec();
        expected.sort_unstable();
        assert_eq!(names, expected);
        for name in BUILTIN_PLUGINS {
            assert!(
                manifest_in(&repo()?, name).is_file(),
                "{name} has no plugins/{name}/phux-plugin.toml"
            );
        }
        Ok(())
    }

    #[test]
    fn only_the_browser_is_on_by_default() -> TestResult {
        assert_eq!(enabled(&config("")?), ["browser"]);
        Ok(())
    }

    #[test]
    fn switched_on_builtin_appends_after_user_entries() -> TestResult {
        let mut cfg = config(
            "[builtin-plugins]\nbrowser = false\ncontinuum = true\n\n[[plugins]]\nmanifest = \"/mine/phux-plugin.toml\"\n",
        )?;
        apply_from(&mut cfg, Path::new("/nowhere/config.toml"), &repo()?);
        assert_eq!(cfg.plugins.len(), 2);
        assert_eq!(cfg.plugins[0].manifest, Path::new("/mine/phux-plugin.toml"));
        assert_eq!(cfg.plugins[1].manifest, manifest_in(&repo()?, "continuum"));
        assert!(cfg.plugins[1].enabled);
        Ok(())
    }

    #[test]
    fn switched_off_builtin_adds_nothing() -> TestResult {
        let mut cfg =
            config("[builtin-plugins]\nbrowser = false\ncontinuum = true\nusage = false\n")?;
        cfg.builtin_plugins.insert("continuum".into(), false);
        apply_from(&mut cfg, Path::new("/nowhere/config.toml"), &repo()?);
        assert!(cfg.plugins.is_empty());
        Ok(())
    }

    #[test]
    fn unknown_name_is_reported_and_ignored() -> TestResult {
        let mut cfg = config("[builtin-plugins]\nbrowser = false\nnot-a-plugin = true\n")?;
        assert_eq!(unknown(&cfg).collect::<Vec<_>>(), ["not-a-plugin"]);
        assert!(enabled(&cfg).is_empty());
        apply_from(&mut cfg, Path::new("/nowhere/config.toml"), &repo()?);
        assert!(cfg.plugins.is_empty());
        Ok(())
    }

    #[test]
    fn builtin_already_listed_by_id_is_not_added_twice() -> TestResult {
        let listed = repo()?.join("plugins/continuum/phux-plugin.toml");
        let mut cfg = config(&format!(
            "[builtin-plugins]\nbrowser = false\ncontinuum = true\nusage = true\n\n[[plugins]]\nmanifest = {:?}\nenabled = false\n",
            listed.display().to_string()
        ))?;
        // A different copy of the same plugin id, e.g. an older snapshot.
        let snapshot = tempfile::tempdir()?;
        for name in ["continuum", "usage"] {
            let dir = snapshot.path().join("plugins").join(name);
            std::fs::create_dir_all(&dir)?;
            std::fs::copy(
                repo()?.join("plugins").join(name).join("phux-plugin.toml"),
                dir.join("phux-plugin.toml"),
            )?;
        }
        apply_from(&mut cfg, Path::new("/nowhere/config.toml"), snapshot.path());
        let manifests: Vec<_> = cfg.plugins.iter().map(|e| e.manifest.clone()).collect();
        assert_eq!(manifests, [listed, manifest_in(snapshot.path(), "usage")]);
        Ok(())
    }

    #[test]
    fn missing_snapshot_manifest_is_skipped() -> TestResult {
        let mut cfg = config("[builtin-plugins]\nbrowser = false\ncontinuum = true\n")?;
        let empty = tempfile::tempdir()?;
        apply_from(&mut cfg, Path::new("/nowhere/config.toml"), empty.path());
        assert!(cfg.plugins.is_empty());
        Ok(())
    }
}
