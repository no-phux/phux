//! Local distro discovery and atomic selection. Deliberately no socket path.

use std::path::Path;
use std::process::ExitCode;

use phux_config::distro::{
    current_distro, list_distros_in, resolve_distro_in, search_dirs, switch_distro,
};

use super::super::config_action::DistroAction;

const RELOAD: &str = "Saved locally; run `phux config reload` for running clients. Server startup settings apply on the next server start.";

pub(super) fn run(action: &DistroAction) -> ExitCode {
    let json = match action {
        DistroAction::List { json }
        | DistroAction::Current { json }
        | DistroAction::Use { json, .. }
        | DistroAction::Off { json } => *json,
    };
    match execute(action, json) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => crate::commands::json_err::Refusal::new(
            crate::commands::json_err::codes::INVALID_CONFIG,
            message,
            "check the distro path and `phux config check`; no selection was changed",
            1,
        )
        .emit(json),
    }
}

fn execute(action: &DistroAction, json: bool) -> Result<(), String> {
    let config = phux_config::loader::config_path();
    let dirs = search_dirs(super::CHECKOUT_DISTROS.get().copied());
    if matches!(action, DistroAction::List { .. } | DistroAction::Use { .. }) {
        super::bundled::ensure(&dirs)?;
    }
    match action {
        DistroAction::List { .. } => print_list(&dirs, json)?,
        DistroAction::Current { .. } => {
            let distro = current_distro(&config)?;
            print_selection(&config, distro.as_deref(), json, false)?;
        }
        DistroAction::Use { spec, .. } => select_distro(&config, spec, &dirs, json)?,
        DistroAction::Off { .. } => {
            switch_distro(&config, None)?;
            print_selection(&config, None, json, true)?;
        }
    }
    Ok(())
}

fn select_distro(
    config: &Path,
    spec: &str,
    dirs: &[std::path::PathBuf],
    json: bool,
) -> Result<(), String> {
    let layer = resolve_distro_in(spec, dirs).map_err(|err| err.to_string())?;
    crate::commands::plugin::publication::ensure_private_directory(
        config.parent().ok_or("config has no parent")?,
    )?;
    switch_distro(config, Some(&layer))?;
    print_selection(config, Some(&layer), json, true)?;
    warn_missing_python(&layer);
    Ok(())
}

/// Crew's lead, board and palette entries run `python3`; say so now rather
/// than when a pane fails to start.
fn warn_missing_python(layer: &Path) {
    let crew = layer
        .parent()
        .is_some_and(|dir| dir.join("crew.py").is_file());
    if crew && phux_plugin::executable_path("python3").is_none() {
        warn!("Crew needs python3 3.9 or later on PATH; install it before `phux launch crew`");
    }
}

fn print_list(dirs: &[std::path::PathBuf], json: bool) -> Result<(), String> {
    let distros = list_distros_in(dirs).map_err(|err| err.to_string())?;
    if json {
        return print_json(
            &serde_json::json!({"schema_version": 1, "distros": distros, "search_dirs": dirs}),
        );
    }
    let mut table = crate::human::Table::new(&["DISTRO", "PATH"]);
    for distro in distros {
        table.row([distro.name, distro.path.display().to_string()]);
    }
    table.print();
    Ok(())
}

fn print_selection(
    config: &Path,
    distro: Option<&Path>,
    json: bool,
    saved: bool,
) -> Result<(), String> {
    if json {
        return print_json(&serde_json::json!({
            "schema_version": 1, "config": config, "distro": distro,
            "reload_required": saved, "message": if saved { RELOAD } else { "Configured selection; running clients may differ." }
        }));
    }
    outln!(
        "{}",
        distro.map_or_else(|| "off".to_owned(), |path| path.display().to_string())
    );
    if saved {
        outln!("{RELOAD}");
    }
    Ok(())
}

fn print_json(value: &serde_json::Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    outln!("{text}");
    Ok(())
}
