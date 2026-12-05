pub(super) mod install;
mod json;
mod lock;
mod log;
pub(super) mod publication;
mod registry;
mod scaffold;
pub(super) mod state;
mod state_path;

use std::path::Path;
use std::process::ExitCode;

use phux_config::loader as config_loader;
use phux_config::plugin;

use crate::commands::PluginAction;
use json::{print_plugin_json, print_plugins_json, print_validation_json};
use registry::{
    RegistryEntry, find_entry, load_registry, load_registry_from_path, manifest_path_for_config,
    open_config, own_index, push_entry, remove_entry, set_enabled, update_entry,
};

pub(crate) fn run_plugin(action: &PluginAction) -> ExitCode {
    let _writer = match mutation_json(action) {
        Some(json) => match publication::begin(matches!(
            action,
            PluginAction::Install { .. }
                | PluginAction::Update { .. }
                | PluginAction::Restore { .. }
        )) {
            Ok(writer) => Some(writer),
            Err(err) => return fail(json, &err),
        },
        None => None,
    };
    dispatch(action)
}

fn dispatch(action: &PluginAction) -> ExitCode {
    match action {
        PluginAction::List { json } => run_list(*json),
        PluginAction::New { name, dir, json } => scaffold::run_new(name, dir.as_deref(), *json),
        PluginAction::StatePath { manifest, json } => state_path::run(manifest, *json),
        PluginAction::Validate { manifest, json } => run_validate(manifest.as_deref(), *json),
        PluginAction::Log {
            limit,
            failed,
            json,
            startup,
        } => log::run_log(*limit, *failed, *json, startup.as_ref().map(String::as_str)),
        PluginAction::Install { .. }
        | PluginAction::Update { .. }
        | PluginAction::Restore { .. } => run_package_action(action),
        PluginAction::Link { .. }
        | PluginAction::Unlink { .. }
        | PluginAction::Enable { .. }
        | PluginAction::Disable { .. } => run_registration(action),
    }
}

fn run_package_action(action: &PluginAction) -> ExitCode {
    match action {
        PluginAction::Install {
            reference,
            rev,
            subdir,
            disabled,
            yes,
            json,
        } => install::run_install(
            reference,
            rev.as_deref(),
            subdir.as_deref(),
            *disabled,
            *yes,
            *json,
        ),
        PluginAction::Update {
            name,
            latest,
            yes,
            json,
        } => install::run_update(name.as_deref(), *latest, *yes, *json),
        PluginAction::Restore { name, yes, json } => {
            install::run_restore(name.as_deref(), *yes, *json)
        }
        _ => fail(false, "not a managed package operation"),
    }
}

fn run_registration(action: &PluginAction) -> ExitCode {
    match action {
        PluginAction::Link {
            manifest,
            disabled,
            json,
        } => run_link(manifest, !disabled, *json),
        PluginAction::Unlink { id, json } => run_unlink(id, *json),
        PluginAction::Enable { id, json } => run_set_enabled(id, true, *json),
        PluginAction::Disable { id, json } => run_set_enabled(id, false, *json),
        _ => fail(false, "not a plugin registration operation"),
    }
}

const fn mutation_json(action: &PluginAction) -> Option<bool> {
    match action {
        PluginAction::Install { json, .. }
        | PluginAction::Update { json, .. }
        | PluginAction::Restore { json, .. }
        | PluginAction::Link { json, .. }
        | PluginAction::Unlink { json, .. }
        | PluginAction::Enable { json, .. }
        | PluginAction::Disable { json, .. } => Some(*json),
        _ => None,
    }
}

fn run_list(json: bool) -> ExitCode {
    match load_registry() {
        Ok(entries) if json => print_plugins_json(&entries),
        Ok(entries) => {
            if entries.is_empty() {
                outln!("No plugins configured. Install one with `phux plugin install SOURCE`.");
                return ExitCode::SUCCESS;
            }
            for entry in entries {
                let state = if entry.enabled { "enabled" } else { "disabled" };
                outln!("{} {} ({state})", entry.manifest.id, entry.manifest.version);
            }
            ExitCode::SUCCESS
        }
        Err(err) => fail(json, &err),
    }
}

fn run_link(manifest_arg: &Path, enabled: bool, json: bool) -> ExitCode {
    let manifest = match plugin::load_plugin_manifest(manifest_arg) {
        Ok(manifest) => manifest,
        Err(err) => {
            return fail(
                json,
                &format!("could not load {}: {err}", manifest_arg.display()),
            );
        }
    };
    if let Err(err) = state::migrate(&manifest.plugin_root, &manifest.id) {
        return fail(json, &err);
    }
    let entry = match upsert_config_entry(manifest, enabled) {
        Ok(entry) => entry,
        Err(err) => return fail(json, &err),
    };
    if json {
        print_plugin_json("plugin", &entry)
    } else {
        let state = if enabled { "enabled" } else { "disabled" };
        outln!("linked {} ({state})", entry.manifest.id);
        ExitCode::SUCCESS
    }
}

/// Add or update `manifest`'s `[[plugins]]` entry in `config.toml` (the
/// shared write path behind `phux plugin link` and `phux plugin install`).
fn upsert_config_entry(
    manifest: plugin::PluginManifest,
    enabled: bool,
) -> Result<RegistryEntry, String> {
    let config_path = config_loader::config_path();
    let stored_manifest = manifest_path_for_config(&manifest.manifest_path, &config_path);
    let mut doc = open_config(&config_path)?;
    let mut updated = false;
    for entry in load_registry_from_path(&config_path)? {
        if entry.manifest.id == manifest.id {
            // Only a table of this file's own is edited; an inherited entry
            // is left to its layer and gets one here instead.
            if let Some(own) = own_index(&doc, &config_path, &entry.manifest_path) {
                update_entry(&mut doc, own, &stored_manifest, enabled)?;
                updated = true;
            }
            break;
        }
    }
    if !updated {
        push_entry(&mut doc, &stored_manifest, enabled)?;
    }
    doc.commit()?;
    Ok(RegistryEntry {
        key: "plugins",
        index: 0,
        manifest_text: stored_manifest,
        manifest_path: manifest.manifest_path.clone(),
        enabled,
        manifest,
    })
}

fn run_unlink(id: &str, json: bool) -> ExitCode {
    let config_path = config_loader::config_path();
    let mut doc = match open_config(&config_path) {
        Ok(doc) => doc,
        Err(err) => return fail(json, &err),
    };
    let entry = match find_entry(&doc, &config_path, id) {
        Ok(entry) => entry,
        Err(err) => return fail(json, &err),
    };
    if let Err(err) = remove_entry(&mut doc, entry.key, entry.index) {
        return fail(json, &err);
    }
    if let Err(err) = doc.commit() {
        return fail(json, &err);
    }
    if json {
        print_plugin_json("removed", &entry)
    } else {
        outln!("unlinked {}", entry.manifest.id);
        ExitCode::SUCCESS
    }
}

fn run_set_enabled(id: &str, enabled: bool, json: bool) -> ExitCode {
    let config_path = config_loader::config_path();
    let mut doc = match open_config(&config_path) {
        Ok(doc) => doc,
        Err(err) => return fail(json, &err),
    };
    let mut entry = match find_entry(&doc, &config_path, id) {
        Ok(entry) => entry,
        Err(err) => return fail(json, &err),
    };
    if let Err(err) = set_enabled(&mut doc, entry.key, entry.index, enabled) {
        return fail(json, &err);
    }
    if let Err(err) = doc.commit() {
        return fail(json, &err);
    }
    entry.enabled = enabled;
    // `[[startup]]` sidecars reconcile from this doorbell. No server is
    // not a failure: the next start reads the file.
    signal_startup_reload(json);
    if json {
        print_plugin_json("plugin", &entry)
    } else {
        let state = if enabled { "enabled" } else { "disabled" };
        outln!("{} {state}", entry.manifest.id);
        ExitCode::SUCCESS
    }
}

fn run_validate(manifest_arg: Option<&Path>, json: bool) -> ExitCode {
    manifest_arg.map_or_else(
        || validate_registry(json),
        |path| validate_manifest(path, json),
    )
}

fn validate_manifest(path: &Path, json: bool) -> ExitCode {
    let manifest = match plugin::load_plugin_manifest(path) {
        Ok(manifest) => manifest,
        Err(err) => return fail(json, &format!("could not load {}: {err}", path.display())),
    };
    let entry = RegistryEntry {
        key: "plugins",
        index: 0,
        manifest_text: path.to_string_lossy().into_owned(),
        manifest_path: manifest.manifest_path.clone(),
        enabled: true,
        manifest,
    };
    report_validation(&[entry], json)
}

fn validate_registry(json: bool) -> ExitCode {
    match load_registry() {
        Ok(entries) => report_validation(&entries, json),
        Err(err) => fail(json, &err),
    }
}

/// Verdict for manifests that loaded: valid unless an entry loads but can
/// never act (an `[[events]]` hook whose `on` is not a hook event), which
/// the loader tolerates and the server only warns about.
fn report_validation(entries: &[RegistryEntry], json: bool) -> ExitCode {
    let problems = dead_entry_problems(entries);
    if !problems.is_empty() {
        return fail(json, &problems.join("; "));
    }
    if json {
        return print_validation_json(entries);
    }
    for entry in entries {
        outln!("valid {}", entry.manifest.id);
        if let Some(ui) = &entry.manifest.ui
            && plugin::ui_contract_is_newer(&ui.contract)
        {
            outln!(
                "  [ui] contract {} is newer than this phux's {}: what it adds is absent",
                ui.contract,
                plugin::UI_CONTRACT
            );
        }
    }
    ExitCode::SUCCESS
}

/// One line per dead manifest entry, naming the manifest it is in.
fn dead_entry_problems(entries: &[RegistryEntry]) -> Vec<String> {
    entries
        .iter()
        .flat_map(|entry| {
            plugin::dead_events(&entry.manifest)
                .into_iter()
                .map(|dead| format!("{}: {dead}", entry.manifest_path.display()))
        })
        .collect()
}

/// How many configured plugin manifests load cleanly.
pub(crate) fn valid_manifest_count() -> Result<usize, String> {
    load_registry().map(|entries| entries.len())
}

/// Ring the config-reload doorbell so a running server reconciles
/// `[[startup]]` sidecars. A missing server is quiet: enable and disable
/// still succeed, and the next server start reads the file.
fn signal_startup_reload(json: bool) {
    let socket_path = phux_config::socket::default_socket_path();
    let Ok(rt) = crate::commands::cli_runtime() else {
        return;
    };
    match rt.block_on(super::config::ring_config_reload(&socket_path)) {
        Ok(()) => {
            if !json {
                outln!("signalled the running server");
            }
        }
        Err(super::config::ReloadRingError::NoServer(_)) => {}
        Err(super::config::ReloadRingError::Unconfirmed(refusal)) => {
            error!("config reload could not be confirmed: {refusal}");
        }
    }
}

/// Report a plugin-registry failure: the historical prose line without
/// `--json` (byte-identical, so scripts that grep stderr keep working), or
/// one line of the shared JSON error contract with it.
pub(super) fn fail(json: bool, message: &str) -> ExitCode {
    if json {
        return crate::commands::json_err::Refusal::new(
            crate::commands::json_err::codes::REGISTRY,
            message,
            "run `phux plugin list` to see configured plugins; \
                 `phux config path` names the config file",
            1,
        )
        .emit(true);
    }
    error!("{message}");
    ExitCode::FAILURE
}

/// Run `phux plugin` as parsed.
pub(crate) fn run(args: crate::commands::PluginArgs) -> ExitCode {
    let crate::commands::PluginArgs { action } = args;
    run_plugin(&action)
}
