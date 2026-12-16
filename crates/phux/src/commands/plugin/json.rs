use std::process::ExitCode;

use super::registry::RegistryEntry;

pub(super) fn print_plugin_json(key: &str, entry: &RegistryEntry) -> ExitCode {
    let doc = serde_json::json!({
        "schema_version": 1,
        key: plugin_json(entry),
    });
    crate::output::json(&doc)
}

pub(super) fn print_validation_json(entries: &[RegistryEntry]) -> ExitCode {
    let plugins: Vec<_> = entries.iter().map(plugin_json).collect();
    let doc = serde_json::json!({
        "schema_version": 1,
        "valid": true,
        "plugins": plugins,
    });
    crate::output::json(&doc)
}

fn plugin_json(entry: &RegistryEntry) -> serde_json::Value {
    let mut value = serde_json::json!(entry.manifest);
    // A registry path can name a directory rather than its canonical manifest.
    value["manifest"] = serde_json::json!(entry.manifest_text);
    value["manifest_path"] = serde_json::json!(entry.manifest_path);
    value["enabled"] = entry.enabled.into();
    value
}
