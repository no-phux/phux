//! Which `[[startup]]` entries this server should run.
//!
//! An entry runs only when the manifest's top-level `platforms` and the
//! entry's own `platforms` both allow this OS (an omitted list allows every
//! OS). At most [`MAX_STARTUP_ENTRIES`](phux_config::plugin::MAX_STARTUP_ENTRIES)
//! entries run, taken in `[[plugins]]` order and then manifest order. Later
//! ones are reported as skipped for the cap, not failed validation.

use std::path::Path;

use phux_config::plugin::{self, MAX_STARTUP_ENTRIES, PluginConfigEntry, PluginManifest};

use super::spawn::Owner;
use crate::server::{Maker, Talker};

/// One sidecar the supervisor knows how to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupSpec {
    /// Manifest `id`.
    pub plugin_id: String,
    /// Manifest `name`.
    pub plugin_name: String,
    /// Manifest `version`.
    pub plugin_version: String,
    /// `[[startup]]` id.
    pub startup_id: String,
    /// Argv. `argv[0]` is the program.
    pub command: Vec<String>,
    /// Directory containing the manifest. The child's cwd and `PHUX_PLUGIN_ROOT`.
    pub plugin_root: std::path::PathBuf,
    /// Hash of the already-validated normalized manifest. Semantic declaration
    /// changes restart this entry; comments/whitespace do not create a race.
    pub manifest_hash: u64,
}

impl StartupSpec {
    /// The plugin that names it.
    pub(super) fn owner(&self) -> Owner {
        Owner {
            id: self.plugin_id.clone(),
            name: self.plugin_name.clone(),
            version: self.plugin_version.clone(),
            root: self.plugin_root.clone(),
        }
    }

    /// Identity used for cap-skip logging: plugin, startup id, and normalized manifest.
    /// Reconciliation compares the complete spec, including its package root.
    #[must_use]
    pub(crate) fn key(&self) -> StartupKey {
        StartupKey {
            plugin_id: self.plugin_id.clone(),
            startup_id: self.startup_id.clone(),
            manifest_hash: self.manifest_hash,
        }
    }
}

/// Identity used to deduplicate cap-skip logs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct StartupKey {
    /// Manifest `id`.
    pub plugin_id: String,
    /// `[[startup]]` id.
    pub startup_id: String,
    /// [`StartupSpec::manifest_hash`].
    pub manifest_hash: u64,
}

/// The sidecars to start, and the ones past the global cap.
#[derive(Debug, Clone, Default)]
pub struct StartupCatalog {
    /// Entries that get a process, in start order.
    pub admitted: Vec<StartupSpec>,
    /// Entries past the global cap, in the same order. Each is logged
    /// `skipped: cap` and not started.
    pub skipped_cap: Vec<StartupSpec>,
    /// Programs that are started when a tile of theirs is asked for, in the
    /// same order.
    pub creators: Vec<Maker>,
    /// Programs that read the conversations of agents, in the same order.
    pub(crate) talkers: Vec<Talker>,
    /// Exact shared validated source; no second manifest-byte read.
    pub snapshot: Option<phux_plugin::catalog::CatalogSnapshot>,
    /// Event-hook owner replacement prepared from the same source.
    pub hooks: Option<crate::hooks::HookCatalog>,
}

/// Build a catalog from `[[plugins]]`, in the order they appear.
///
/// Disabled/platform-excluded declarations are omitted, but every configured
/// row remains in the shared snapshot. The activation owner rejects invalid
/// initial/replacement snapshots as a whole rather than silently skipping rows.
#[must_use]
pub(crate) fn catalog_from_plugins(
    config_path: &Path,
    plugins: &[PluginConfigEntry],
) -> StartupCatalog {
    let snapshot = phux_plugin::catalog::CatalogSnapshot::from_entries(config_path, plugins, 0);
    from_snapshot(snapshot)
}

/// Prepare a complete replacement. Any invalid enabled manifest rejects the
/// generation instead of silently retiring its previously running sidecars.
pub(super) fn prepare_catalog(
    config_path: &Path,
    plugins: &[PluginConfigEntry],
) -> Result<StartupCatalog, String> {
    let snapshot = phux_plugin::catalog::CatalogSnapshot::from_entries(config_path, plugins, 0);
    validate_snapshot(&snapshot)?;
    Ok(from_snapshot(snapshot))
}

pub(super) fn validate_snapshot(
    snapshot: &phux_plugin::catalog::CatalogSnapshot,
) -> Result<(), String> {
    use phux_plugin::catalog::CatalogStatus;
    let mut errors: Vec<_> = snapshot
        .rows
        .iter()
        .filter(|row| {
            row.enabled
                && (matches!(row.status, CatalogStatus::Invalid | CatalogStatus::Conflict)
                    || !row.invalid_contributions.is_empty())
        })
        .map(|row| {
            format!(
                "{}: {}",
                row.manifest_path.display(),
                row.diagnostics
                    .iter()
                    .chain(&row.invalid_contributions)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        })
        .collect();
    for manifest in &snapshot.manifests {
        errors.extend(
            plugin::dead_events(manifest)
                .into_iter()
                .map(|error| format!("{}: {error}", manifest.manifest_path.display())),
        );
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    if snapshot.rows.len() > phux_plugin::activation::MAX_ENTRIES {
        return Err("configured plugin count exceeds observation capacity".into());
    }
    Ok(())
}

fn from_snapshot(snapshot: phux_plugin::catalog::CatalogSnapshot) -> StartupCatalog {
    let mut catalog = StartupCatalog::default();
    for manifest in &snapshot.manifests {
        // Hash the already parsed declaration, never re-open a mutable manifest.
        let bytes = serde_json::to_vec(manifest).unwrap_or_default();
        push_manifest(&mut catalog, manifest, hash_bytes(&bytes));
        catalog.creators.extend(creators_of(manifest));
        catalog.talkers.extend(talkers_of(manifest));
    }
    catalog.snapshot = Some(snapshot);
    catalog
}

fn push_manifest(catalog: &mut StartupCatalog, manifest: &PluginManifest, hash: u64) {
    let manifest_allowed = plugin::platforms_allow(manifest.platforms.as_deref());
    for startup in &manifest.startup {
        if !manifest_allowed || !plugin::platforms_allow(startup.platforms.as_deref()) {
            tracing::debug!(
                plugin = %manifest.id,
                startup = %startup.id,
                "startup: platform does not match; skipping"
            );
            continue;
        }
        let spec = StartupSpec {
            plugin_id: manifest.id.clone(),
            plugin_name: manifest.name.clone(),
            plugin_version: manifest.version.clone(),
            startup_id: startup.id.clone(),
            command: command_for(startup),
            plugin_root: manifest.plugin_root.clone(),
            manifest_hash: hash,
        };
        if catalog.admitted.len() < MAX_STARTUP_ENTRIES {
            catalog.admitted.push(spec);
        } else {
            catalog.skipped_cap.push(spec);
        }
    }
}

/// Whether a part of it, which names `platforms`, is for this system.
fn is_for_here(manifest: &PluginManifest, platforms: Option<&[plugin::PluginPlatform]>) -> bool {
    plugin::platforms_allow(manifest.platforms.as_deref()) && plugin::platforms_allow(platforms)
}

fn owner_of(manifest: &PluginManifest) -> Owner {
    Owner {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        root: manifest.plugin_root.clone(),
    }
}

/// The readers of conversations that it names, for this system.
fn talkers_of(manifest: &PluginManifest) -> impl Iterator<Item = Talker> {
    let talks = manifest.talks.iter();
    let talks = talks.filter(|talk| is_for_here(manifest, talk.platforms.as_deref()));
    talks.map(|talk| Talker {
        provider: talk.provider.clone(),
        command: talk.command.iter().map(Into::into).collect(),
        env: talk.env.clone(),
        owner: owner_of(manifest),
    })
}

/// The creators that it names, for this system.
fn creators_of(manifest: &PluginManifest) -> impl Iterator<Item = Maker> {
    let creators = manifest.creators.iter();
    let creators = creators.filter(|one| is_for_here(manifest, one.platforms.as_deref()));
    creators.filter_map(|creator| {
        let command = creator.command.iter().map(Into::into).collect();
        Some(Maker {
            opens: creator.opens.clone(),
            owner: Some(owner_of(manifest)),
            ..Maker::new(creator.name.parse().ok()?, command)
        })
    })
}

/// The entry's argv. A `[[lua.scripts]]` entry runs on this server's own
/// `phux`, so the script runs the Lua runtime that matches the server, not
/// whichever `phux` comes first on `PATH`.
fn command_for(startup: &plugin::PluginManifestStartup) -> Vec<String> {
    let mut command = startup.command.clone();
    if startup.lua.is_some()
        && let (Some(program), Ok(own)) = (command.first_mut(), std::env::current_exe())
    {
        *program = own.to_string_lossy().into_owned();
    }
    command
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_plugin(dir: &Path, id: &str, body: &str) -> std::io::Result<PluginConfigEntry> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join("phux-plugin.toml");
        std::fs::write(
            &path,
            format!(
                "id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\nmin_phux_version = \"0.0.2\"\n{body}"
            ),
        )?;
        Ok(PluginConfigEntry {
            manifest: path,
            enabled: true,
        })
    }

    fn startup(id: &str, platforms: &str) -> String {
        format!("[[startup]]\nid = \"{id}\"\n{platforms}command = [\"sleep\", \"30\"]\n")
    }

    #[test]
    fn global_cap_follows_plugin_order_and_skips_the_rest() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut a = String::new();
        for n in 0..5 {
            a.push_str(&startup(&format!("a{n}"), ""));
        }
        let mut b = String::new();
        for n in 0..4 {
            b.push_str(&startup(&format!("b{n}"), ""));
        }
        let plugins = vec![
            write_plugin(&tmp.path().join("a"), "plug.a", &a)?,
            write_plugin(&tmp.path().join("b"), "plug.b", &b)?,
        ];
        let catalog = catalog_from_plugins(tmp.path(), &plugins);
        let ids: Vec<_> = catalog
            .admitted
            .iter()
            .map(|spec| spec.startup_id.as_str())
            .collect();
        assert_eq!(ids, ["a0", "a1", "a2", "a3", "a4", "b0", "b1", "b2"]);
        assert_eq!(catalog.skipped_cap.len(), 1);
        assert_eq!(catalog.skipped_cap[0].startup_id, "b3");
        assert_eq!(catalog.skipped_cap[0].plugin_id, "plug.b");
        Ok(())
    }

    #[test]
    fn lua_scripts_run_on_the_servers_own_binary() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("lua");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("watch.lua"), "rex.on('terminal.bell', print)\n")?;
        let body = format!(
            "{}[[lua.scripts]]\nname = \"watch\"\npath = \"watch.lua\"\n",
            startup("web", "")
        );
        let plugin = write_plugin(&dir, "plug.lua", &body)?;
        let catalog = catalog_from_plugins(tmp.path(), &[plugin]);
        let [web, watch] = catalog.admitted.as_slice() else {
            panic!("two sidecars: {:?}", catalog.admitted);
        };
        assert_eq!(web.command, ["sleep", "30"]);
        let own = std::env::current_exe()?;
        assert_eq!(watch.startup_id, "watch");
        assert_eq!(watch.command[0], own.to_string_lossy());
        assert_eq!(watch.command[1..3], ["lua".to_owned(), "script".to_owned()]);
        Ok(())
    }

    #[test]
    fn disabled_plugins_do_not_consume_the_cap() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut disabled = write_plugin(&tmp.path().join("off"), "plug.off", &startup("off", ""))?;
        disabled.enabled = false;
        let on = write_plugin(&tmp.path().join("on"), "plug.on", &startup("on", ""))?;
        let catalog = catalog_from_plugins(tmp.path(), &[disabled, on]);
        assert_eq!(catalog.admitted.len(), 1);
        assert_eq!(catalog.admitted[0].startup_id, "on");
        assert!(catalog.skipped_cap.is_empty());
        Ok(())
    }

    #[test]
    fn entry_platforms_are_anded_with_the_manifest() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let this = if cfg!(target_os = "linux") {
            "linux"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "windows"
        };
        let other = if this == "linux" { "windows" } else { "linux" };
        let body = format!(
            "platforms = [\"{this}\"]\n{}\n{}\n{}\n",
            startup("both", &format!("platforms = [\"{this}\"]\n")),
            startup("entry-other", &format!("platforms = [\"{other}\"]\n")),
            startup("manifest-only", ""),
        );
        let wrong_manifest = format!(
            "platforms = [\"{other}\"]\n{}",
            startup("manifest-blocks", &format!("platforms = [\"{this}\"]\n")),
        );
        let plugins = vec![
            write_plugin(&tmp.path().join("ok"), "plug.ok", &body)?,
            write_plugin(&tmp.path().join("no"), "plug.no", &wrong_manifest)?,
        ];
        let catalog = catalog_from_plugins(tmp.path(), &plugins);
        let ids: Vec<_> = catalog
            .admitted
            .iter()
            .map(|spec| spec.startup_id.as_str())
            .collect();
        assert_eq!(ids, ["both", "manifest-only"]);
        assert!(catalog.skipped_cap.is_empty());
        Ok(())
    }

    #[test]
    fn invalid_enabled_manifest_rejects_replacement_but_disabled_does_not()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let valid = write_plugin(&tmp.path().join("valid"), "plug.valid", &startup("web", ""))?;
        let mut broken = write_plugin(&tmp.path().join("broken"), "plug.broken", "invalid = [")?;
        assert!(prepare_catalog(tmp.path(), &[valid.clone(), broken.clone()]).is_err());
        broken.enabled = false;
        let prepared = prepare_catalog(tmp.path(), &[valid, broken])?;
        assert_eq!(prepared.admitted.len(), 1);
        Ok(())
    }

    #[test]
    fn normalized_manifest_hash_is_stable_and_semantic_changes_replace_it() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let plugin = write_plugin(&tmp.path().join("p"), "plug.p", &startup("web", ""))?;
        let first = catalog_from_plugins(tmp.path(), std::slice::from_ref(&plugin));
        let second = catalog_from_plugins(tmp.path(), std::slice::from_ref(&plugin));
        assert_eq!(
            first.admitted[0].manifest_hash,
            second.admitted[0].manifest_hash
        );
        let path = tmp.path().join("p").join("phux-plugin.toml");
        let mut text = std::fs::read_to_string(&path)?;
        text.push_str("\n# whitespace is not a new normalized generation\n");
        std::fs::write(&path, &text)?;
        let unchanged = catalog_from_plugins(tmp.path(), std::slice::from_ref(&plugin));
        assert_eq!(first.admitted, unchanged.admitted);
        text = text.replace("\"sleep\", \"30\"", "\"sleep\", \"31\"");
        std::fs::write(&path, text)?;
        let third = catalog_from_plugins(tmp.path(), &[plugin]);
        assert_ne!(
            first.admitted[0].manifest_hash,
            third.admitted[0].manifest_hash
        );
        Ok(())
    }
}
