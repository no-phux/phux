//! Canonical state resolution for direct managed scripts without runtime env.
use std::path::Path;
use std::process::ExitCode;

pub(super) fn run(manifest: &Path, json: bool) -> ExitCode {
    match resolve(manifest) {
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
fn resolve(manifest: &Path) -> Result<(String, std::path::PathBuf), String> {
    let manifest =
        phux_config::plugin::load_plugin_manifest(manifest).map_err(|error| error.to_string())?;
    let state = phux_plugin::paths::default_plugin_state_dir(&manifest.id);
    super::publication::ensure_private_directory(&state)?;
    Ok((manifest.id, state))
}
