//! `phux plugin remove`: unlink a plugin and forget its install, so
//! `update` and `restore` stop fetching it. Its immutable revisions stay
//! on disk, as old revisions do after an update.
use super::*;

/// What `remove` changed.
struct Removed {
    unlinked: bool,
    uninstalled: bool,
    directory: Option<PathBuf>,
}

pub(in crate::commands::plugin) fn run_remove(
    id: &str,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    match remove(id, socket) {
        Ok(removed) => report(id, &removed, json),
        Err(err) => fail(json, &err),
    }
}

fn remove(id: &str, socket: Option<PathBuf>) -> Result<Removed, String> {
    let plugins = plugins_data_dir()?;
    let mut lock = read_lockfile(&plugins)?;
    let before_lock = lock.clone();
    let config = phux_config::loader::config_path();
    let mut doc = registry::open_config(&config)?;
    let locked = lock.plugins.iter().position(|entry| entry.id == id);
    let directory = locked.and_then(|index| {
        locked_directory(&plugins, &lock.plugins[index])
            .ok()
            .flatten()
    });
    let configured = configured_index(&doc, &config, id, locked.is_some(), directory.as_deref())?;
    if let Some((key, index)) = configured {
        registry::remove_entry(&mut doc, key, index)?;
    }
    if let Some(index) = locked {
        lock.plugins.remove(index);
    }
    publication::publish(&plugins, doc, &lock, before_lock)?;
    if configured.is_some() {
        // Stop its `[[startup]]` sidecars and Lua scripts in a running server.
        super::super::signal_startup_reload(true, socket);
    }
    Ok(Removed {
        unlinked: configured.is_some(),
        uninstalled: locked.is_some(),
        directory,
    })
}

/// The plugin's own `[[plugins]]` table, or `None` when only
/// `plugins.lock` names it. An install is found through its locked revision
/// without loading any manifest, so a plugin this phux refuses (say, one
/// needing a newer `rex_api`) can still be removed; anything else by id.
fn configured_index(
    doc: &toml_edit::DocumentMut,
    config: &Path,
    id: &str,
    locked: bool,
    directory: Option<&Path>,
) -> Result<Option<(&'static str, usize)>, String> {
    let Some(manifest) = directory.map(|dir| dir.join("phux-plugin.toml")) else {
        return match registry::find_entry(doc, config, id) {
            Ok(entry) => Ok(Some((entry.key, entry.index))),
            Err(_) if locked => Ok(None),
            Err(err) => Err(format!("{err}, and plugins.lock records no install of it")),
        };
    };
    if let Some(found) = registry::own_index(doc, config, &manifest) {
        return Ok(Some(found));
    }
    if registered_by_a_layer(config, &manifest)? {
        // Forgetting the install would leave a layer running unlocked code.
        return Err(format!(
            "plugin {} comes from a config layer (`extends`), not {}; drop it there first",
            crate::output::quoted(id),
            config.display()
        ));
    }
    Ok(None)
}

/// Whether the effective config, layers included, points at `manifest`.
fn registered_by_a_layer(config: &Path, manifest: &Path) -> Result<bool, String> {
    let canonical =
        |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let wanted = canonical(manifest);
    let entries = phux_config::loader::load_from(config)
        .map_err(|err| err.to_string())?
        .plugins;
    Ok(entries
        .iter()
        .any(|entry| canonical(&plugin::resolve_manifest_path(&entry.manifest, config)) == wanted))
}

fn report(id: &str, removed: &Removed, json: bool) -> ExitCode {
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "removed": {
                "id": id,
                "unlinked": removed.unlinked,
                "uninstalled": removed.uninstalled,
                "directory": removed.directory,
            },
        }));
    }
    outln!("removed {id}");
    if let Some(directory) = &removed.directory {
        outln!("its files stay in {}", directory.display());
    }
    ExitCode::SUCCESS
}
