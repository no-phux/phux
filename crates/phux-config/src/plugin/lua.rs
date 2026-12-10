//! `[lua]`: event scripts a plugin runs on phux's Rex-compatible Lua, as
//! `rex-plugin.toml` declares them for rexd.
//!
//! Each `[[lua.scripts]]` entry becomes a `[[startup]]` sidecar that runs
//! `phux lua script`, so the server supervises it like any other sidecar:
//! restarts with backoff, a log, and a row in `phux plugin health`.

use std::path::Path;

use serde::Deserialize;

use super::validate::{check_plugin_file, normalize_id};
use super::{
    PluginLuaCapabilities, PluginManifestError, PluginManifestLuaScript, PluginManifestStartup,
    PluginPlatform,
};

/// `[lua]` as written.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RawPluginManifestLua {
    /// Event scripts the server keeps running, each as its own process.
    #[serde(default)]
    scripts: Vec<RawPluginManifestLuaScript>,
    /// What the plugin's Lua may reach. Nothing by default.
    #[serde(default)]
    capabilities: PluginLuaCapabilities,
}

/// One `[[lua.scripts]]` entry as written.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestLuaScript {
    /// Names the script in `phux plugin health` and its log. Same rules as
    /// a `[[startup]]` id, and unique among them.
    name: String,
    /// The `.lua` file, relative to the plugin root.
    path: String,
    /// Only on these platforms. Every one when omitted.
    #[serde(default)]
    platforms: Option<Vec<PluginPlatform>>,
}

/// The `[[startup]]` entries `[lua]` declares, after validating each script.
pub(super) fn startup_entries(
    raw: RawPluginManifestLua,
    plugin_root: &Path,
) -> Result<Vec<PluginManifestStartup>, PluginManifestError> {
    raw.scripts
        .into_iter()
        .map(|script| startup_entry(script, &raw.capabilities, plugin_root))
        .collect()
}

fn startup_entry(
    raw: RawPluginManifestLuaScript,
    capabilities: &PluginLuaCapabilities,
    plugin_root: &Path,
) -> Result<PluginManifestStartup, PluginManifestError> {
    let id = normalize_id(&raw.name, false, "plugin lua script name")?;
    let relative = raw.path.trim();
    check_plugin_file(relative, plugin_root, "lua", "plugin [[lua.scripts]] path")?;
    let path = plugin_root.join(relative);
    let granted = serde_json::to_string(capabilities)
        .map_err(|err| PluginManifestError::Invalid(format!("plugin [lua.capabilities]: {err}")))?;
    Ok(PluginManifestStartup {
        id,
        platforms: raw.platforms,
        command: vec![
            "phux".to_owned(),
            "lua".to_owned(),
            "script".to_owned(),
            path.to_string_lossy().into_owned(),
            "--capabilities".to_owned(),
            granted,
        ],
        lua: Some(PluginManifestLuaScript {
            path,
            capabilities: capabilities.clone(),
        }),
    })
}

#[cfg(test)]
mod tests;
