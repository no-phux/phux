//! Canonical state resolution for direct managed scripts without runtime env.
use std::path::Path;
use std::process::ExitCode;

pub(super) fn run(manifest: &Path, default_for_script: bool, json: bool) -> ExitCode {
    match resolve(manifest, default_for_script) {
        Ok((id, state)) if json => crate::output::json(&serde_json::json!({
            "schema_version": 1, "id": id, "state_path": state,
        })),
        Ok((_, state)) => {
            outln!("{}", state.display());
            ExitCode::SUCCESS
        }
        Err(error) => super::fail(json, &error),
    }
}
fn resolve(
    manifest: &Path,
    default_for_script: bool,
) -> Result<(String, std::path::PathBuf), String> {
    let manifest =
        phux_config::plugin::load_plugin_manifest(manifest).map_err(|error| error.to_string())?;
    if default_for_script && !managed_root(&manifest.plugin_root)? {
        return Ok((manifest.id, manifest.plugin_root.join("state")));
    }
    let state = phux_plugin::paths::default_plugin_state_dir(&manifest.id);
    super::publication::ensure_private_directory(&state)?;
    Ok((manifest.id, state))
}

fn managed_root(root: &Path) -> Result<bool, String> {
    let store =
        phux_config::plugin::installed_dir().ok_or("package store directory is unavailable")?;
    let physical = match store.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => store,
        Err(error) => return Err(format!("cannot determine managed state ownership: {error}")),
    };
    Ok(root.starts_with(physical))
}
