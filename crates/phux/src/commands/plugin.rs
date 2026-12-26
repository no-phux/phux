mod builtin;
pub(super) mod install;
pub(in crate::commands) use install::{PackageEvidence, observe_packages};
mod health;
pub(in crate::commands) use health::observe as observe_live;
mod json;
mod listing;
mod lock;
mod log;
pub(super) mod publication;
mod registry;
mod scaffold;
pub(super) mod state;
mod state_path;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::loader as config_loader;
use phux_config::plugin;

use crate::commands::PluginAction;
use json::{print_plugin_json, print_validation_json};
use registry::{
    RegistryEntry, find_entry, load_registry, load_registry_from_path, manifest_path_for_config,
    open_config, own_index, push_entry, remove_entry, set_enabled, update_entry,
};

pub(super) const fn socketless(action: &PluginAction) -> Option<&'static str> {
    match action {
        PluginAction::New { .. }
        | PluginAction::StatePath { .. }
        | PluginAction::Validate { .. }
        | PluginAction::Log { .. } => Some("plugin"),
        _ => None,
    }
}

pub(crate) fn run(action: &PluginAction, socket: Option<PathBuf>) -> ExitCode {
    let _writer = match mutation_json(action) {
        Some(json) => match publication::begin(matches!(
            action,
            PluginAction::Install { .. }
                | PluginAction::Update { .. }
                | PluginAction::Restore { .. }
                | PluginAction::Remove { .. }
        )) {
            Ok(writer) => Some(writer),
            Err(err) => return fail(json, &err),
        },
        None => None,
    };
    dispatch(action, socket)
}

fn dispatch(action: &PluginAction, socket: Option<PathBuf>) -> ExitCode {
    match action {
        PluginAction::List { json } => health::run(None, *json, false, socket),
        PluginAction::Inspect { name, json } => health::run(name.as_deref(), *json, true, socket),
        PluginAction::New { name, dir, json } => scaffold::run_new(name, dir.as_deref(), *json),
        PluginAction::StatePath {
            manifest,
            default_for_script,
            json,
        } => state_path::run(manifest, *default_for_script, *json),
        PluginAction::Validate { manifest, json } => run_validate(manifest.as_deref(), *json),
        PluginAction::Log {
            limit,
            failed,
            json,
            startup,
        } => {
            let socket = socket.unwrap_or_else(phux_config::socket::default_socket_path);
            match state_beside(&socket) {
                Ok(state) => log::run_log(*limit, *failed, *json, startup.as_deref(), &state),
                Err(why) => fail(*json, &why),
            }
        }
        PluginAction::Install {
            reference,
            rev,
            subdir,
            disabled,
            yes,
            json,
        } => then_reload(
            install::run_install(
                reference,
                rev.as_deref(),
                subdir.as_deref(),
                *disabled,
                *yes,
                *json,
            ),
            *json,
            socket,
        ),
        PluginAction::Update {
            name,
            latest,
            yes,
            json,
        } => then_reload(
            install::run_update(name.as_deref(), *latest, *yes, *json),
            *json,
            socket,
        ),
        PluginAction::Restore { name, yes, json } => {
            let done = install::run_restore(name.as_deref(), *yes, *json);
            then_reload(done, *json, socket)
        }
        PluginAction::Remove { id, json } => install::run_remove(id, *json, socket),
        PluginAction::Link {
            manifest,
            disabled,
            json,
        } => then_reload(run_link(manifest, !disabled, *json), *json, socket),
        PluginAction::Unlink { id, json } => then_reload(run_unlink(id, *json), *json, socket),
        PluginAction::Enable { id, json } => run_set_enabled(id, true, *json, socket),
        PluginAction::Disable { id, json } => run_set_enabled(id, false, *json, socket),
    }
}

/// Where the server on `socket` keeps the logs of what it runs.
#[cfg_attr(
    not(feature = "line2"),
    expect(clippy::unnecessary_wraps, reason = "only a 2.0 server's can fail")
)]
fn state_beside(socket: &Path) -> Result<PathBuf, String> {
    #[cfg(feature = "line2")]
    if phux_config::socket::is_line_two(socket) {
        let dir = phux_server::server2::dir_seen(socket);
        return dir.map_err(|why| format!("the server's directory: {why}"));
    }
    #[cfg(not(feature = "line2"))]
    let _ = socket;
    Ok(phux_config::instance::state_dir())
}

/// A server that runs takes up what changed, and tells its attached clients.
fn then_reload(done: ExitCode, json: bool, socket: Option<PathBuf>) -> ExitCode {
    if done == ExitCode::SUCCESS {
        signal_startup_reload(json, socket);
    }
    done
}

const fn mutation_json(action: &PluginAction) -> Option<bool> {
    match action {
        PluginAction::Install { json, .. }
        | PluginAction::Update { json, .. }
        | PluginAction::Restore { json, .. }
        | PluginAction::Remove { json, .. }
        | PluginAction::Link { json, .. }
        | PluginAction::Unlink { json, .. }
        | PluginAction::Enable { json, .. }
        | PluginAction::Disable { json, .. } => Some(*json),
        _ => None,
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

fn run_set_enabled(id: &str, enabled: bool, json: bool, socket: Option<PathBuf>) -> ExitCode {
    let config_path = config_loader::config_path();
    let mut doc = match open_config(&config_path) {
        Ok(doc) => doc,
        Err(err) => return fail(json, &err),
    };
    if let Some(name) = builtin::target(&doc, &config_path, id) {
        return run_set_builtin(doc, &config_path, name, enabled, json, socket);
    }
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
    signal_startup_reload(json, socket);
    if json {
        print_plugin_json("plugin", &entry)
    } else {
        let state = if enabled { "enabled" } else { "disabled" };
        outln!("{} {state}", entry.manifest.id);
        ExitCode::SUCCESS
    }
}

/// `phux plugin enable|disable` for a built-in: write its
/// `[builtin-plugins]` key, publish the bundle it loads from, and ring the
/// reload doorbell.
fn run_set_builtin(
    mut doc: phux_config::document::ConfigDocument,
    config_path: &Path,
    name: &str,
    enabled: bool,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    if let Err(err) = builtin::set(&mut doc, name, enabled) {
        return fail(json, &err);
    }
    if let Err(err) = doc.commit() {
        return fail(json, &err);
    }
    if enabled && let Err(err) = builtin::publish(config_path) {
        return fail(json, &err);
    }
    signal_startup_reload(json, socket);
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "builtin": { "name": name, "enabled": enabled },
        }));
    }
    let state = if enabled { "enabled" } else { "disabled" };
    outln!("built-in plugin {name} {state}");
    ExitCode::SUCCESS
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
        Err(err) => {
            return crate::commands::json_err::Refusal::new(
                crate::commands::json_err::codes::REGISTRY,
                format!("could not load {}: {err}", path.display()),
                "check the path and phux-plugin.toml; `phux plugin new NAME` creates a valid example",
                1,
            )
            .emit(json);
        }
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
        if !entry.manifest.skipped.is_empty() {
            outln!(
                "  has parts for a newer phux, which this one leaves out: {}",
                entry.manifest.skipped.join(", ")
            );
        }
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

/// Ring the config-reload doorbell so a running server reconciles
/// `[[startup]]` sidecars. A missing server is quiet: enable and disable
/// still succeed, and the next server start reads the file.
fn signal_startup_reload(json: bool, socket: Option<PathBuf>) {
    let socket_path = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    let Ok(rt) = crate::commands::cli_runtime() else {
        return;
    };
    match rt.block_on(super::config::ring_config_reload(&socket_path)) {
        Ok(_) => {
            if !json {
                outln!("signalled the running server");
            }
        }
        Err(super::config::ReloadRingError::NoServer(_)) => {}
        Err(super::config::ReloadRingError::Unconfirmed(refusal)) => {
            error!("config reload could not be confirmed: {refusal}");
        }
        Err(super::config::ReloadRingError::Refused(reason)) => {
            error!("the server refused the config and kept the running one: {reason}");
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
