// Kept beside the loader so raw manifest schema and normalization share one definition.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawPluginManifestAction {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    contexts: Vec<String>,
    #[serde(default)]
    platforms: Option<Vec<PluginPlatform>>,
    command: Vec<String>,
    #[serde(default)]
    keys: Option<String>,
    #[serde(default)]
    shortcut: Option<String>,
    #[serde(default)]
    protocol: super::ActionProtocol,
    #[serde(default)]
    capabilities: Vec<super::Capability>,
}

fn normalize_action(
    raw: RawPluginManifestAction,
) -> Result<PluginManifestAction, PluginManifestError> {
    let contexts = raw
        .contexts
        .iter()
        .map(|context| non_empty(context, "plugin action context"))
        .collect::<Result<Vec<_>, _>>()?;
    super::invocation::validate_capabilities(raw.protocol, &raw.capabilities)?;
    Ok(PluginManifestAction {
        id: normalize_id(&raw.id, false, "plugin action id")?,
        title: non_empty(&raw.title, "plugin action title")?,
        description: raw.description.as_deref().and_then(trim_optional),
        contexts,
        platforms: raw.platforms,
        command: normalize_command(&raw.command)?,
        keys: raw.keys.as_deref().and_then(trim_optional),
        shortcut: super::invocation::normalize_shortcut(raw.shortcut.as_deref())?,
        protocol: raw.protocol,
        capabilities: raw.capabilities,
    })
}
