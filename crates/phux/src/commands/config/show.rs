//! `phux config show`: the merged config, the defaults, or which layer set each key.

use std::process::ExitCode;

use phux_config::loader as config_loader;

use super::config_json;

/// `phux config show [--default | --layers [--json]]`: `--default` echoes the
/// embedded defaults verbatim; plain `show` renders the merged document;
/// `--layers` renders which layer set each key and array element. No mode
/// prints a `[defaults.env]` value.
pub(super) fn run_config_show(default: bool, layers: bool, json: bool) -> ExitCode {
    if default {
        out!("{}", phux_config::DEFAULT_CONFIG_TOML);
        return ExitCode::SUCCESS;
    }
    let path = config_loader::config_path();
    let user_input = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            return invalid(json, format!("could not read {}: {err}", path.display()));
        }
    };
    if layers {
        let provenance = match phux_config::merged_config_with_provenance(&user_input, &path) {
            Ok((_, provenance)) => provenance,
            Err(err) => return invalid(json, err.to_string()),
        };
        if json {
            return config_json::print_layers_json(&path, &provenance);
        }
        return print_layers_human(&provenance);
    }
    let mut merged = match phux_config::merged_config_table(&user_input, &path) {
        Ok(table) => table,
        Err(err) => {
            error!("{err}");
            return ExitCode::FAILURE;
        }
    };
    redact_env(&mut merged);
    match toml::to_string(&merged) {
        Ok(rendered) => {
            out!("{rendered}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            error!("could not render config: {err}");
            ExitCode::FAILURE
        }
    }
}

/// `[defaults.env]` values are secrets (tokens, paths): show the names only,
/// since this output gets pasted into issues. `--layers` never prints values.
fn redact_env(merged: &mut toml::Table) {
    let env = merged
        .get_mut("defaults")
        .and_then(toml::Value::as_table_mut)
        .and_then(|defaults| defaults.get_mut("env"))
        .and_then(toml::Value::as_table_mut);
    for (_, value) in env.into_iter().flat_map(|env| env.iter_mut()) {
        *value = toml::Value::String("<redacted>".to_owned());
    }
}

/// A config that cannot be read or merged: `invalid_config`, exit 1.
fn invalid(json: bool, message: String) -> ExitCode {
    let remedy = "fix the file, then run `phux config check`";
    crate::commands::json_err::Refusal::new(
        crate::commands::json_err::codes::INVALID_CONFIG,
        message.clone(),
        remedy,
        1,
    )
    .with_human(vec![message])
    .emit(json)
}

/// Render the provenance view: the layer stack, then one row per
/// effective leaf key (arrays expand to one row per element) tagged
/// with the 1-based index and short name of the owning layer.
fn print_layers_human(provenance: &phux_config::ConfigProvenance) -> ExitCode {
    outln!("layers (merge order; later layers win):");
    for (i, layer) in provenance.layers.iter().enumerate() {
        let label = match layer {
            phux_config::LayerSource::Defaults => "defaults (embedded)".to_owned(),
            phux_config::LayerSource::Extended(p) => p.display().to_string(),
            phux_config::LayerSource::User(p) => format!("{} (user)", p.display()),
        };
        outln!("  [{}] {label}", i + 1);
    }
    outln!();
    outln!("keys:");
    let mut rows: Vec<(String, usize)> = Vec::new();
    for (key, origin) in &provenance.keys {
        match origin.elements.as_deref() {
            Some(elements) if !elements.is_empty() => {
                for (i, layer) in elements.iter().enumerate() {
                    rows.push((format!("{key}[{i}]"), *layer));
                }
            }
            _ => rows.push((key.clone(), origin.layer)),
        }
    }
    let width = rows.iter().map(|(key, _)| key.len()).max().unwrap_or(0);
    for (key, layer) in rows {
        let label = provenance
            .layers
            .get(layer)
            .map_or_else(|| "?".to_owned(), layer_short_label);
        outln!("  {key:<width$}  <- [{}] {label}", layer + 1);
    }
    ExitCode::SUCCESS
}

/// Short per-row tag for a layer: `defaults`, the layer file's name,
/// or `user`. The 1-based index printed beside it disambiguates layers
/// whose file names collide.
fn layer_short_label(layer: &phux_config::LayerSource) -> String {
    match layer {
        phux_config::LayerSource::Defaults => "defaults".to_owned(),
        phux_config::LayerSource::Extended(p) => p.file_name().map_or_else(
            || p.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
        phux_config::LayerSource::User(_) => "user".to_owned(),
    }
}
