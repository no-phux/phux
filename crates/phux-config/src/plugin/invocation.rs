//! Manifest-facing invocation declarations shared by all adapters.
use super::PluginManifestError;
use serde::{Deserialize, Serialize};

/// Opt-in action transport. Omission preserves legacy captured output.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum ActionProtocol {
    /// Ordinary command with captured output.
    #[default]
    Legacy,
    /// Bounded newline-delimited JSON dialogue.
    StdioV1,
}

/// Typed capabilities; unknown names fail manifest validation.
#[derive(
    Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, schemars::JsonSchema,
)]
pub enum Capability {
    #[serde(rename = "client.pick")]
    /// Searchable selection on the invoking client.
    ClientPick,
    #[serde(rename = "client.input")]
    /// Text input on the invoking client.
    ClientInput,
    #[serde(rename = "panes.read")]
    /// Captured-session pane facts.
    PanesRead,
    #[serde(rename = "paths.read")]
    /// Authorized path search on the captured pane's host and cwd.
    PathsRead,
    #[serde(rename = "panes.focus")]
    /// Client-local focus.
    PanesFocus,
    #[serde(rename = "panes.resize")]
    /// Client-local arrangement resize.
    PanesResize,
    #[serde(rename = "panes.open")]
    /// Open a manifest-declared pane.
    PanesOpen,
    #[serde(rename = "panes.close")]
    /// Close invocation-owned presentation.
    PanesClose,
    #[serde(rename = "panes.paste")]
    /// Paste through ordinary untrusted-input admission.
    PanesPaste,
    #[serde(rename = "client.notify")]
    /// Client-local notice.
    ClientNotify,
}

pub(super) fn normalize_shortcut(
    value: Option<&str>,
) -> Result<Option<String>, PluginManifestError> {
    let Some(value) = value else { return Ok(None) };
    let normalized = value.trim().to_ascii_lowercase();
    let parts: Vec<_> = normalized.split('+').collect();
    let Some((key, modifiers)) = parts.split_last() else {
        return Err(shortcut_error());
    };
    if modifiers.is_empty()
        || key.chars().count() != 1
        || !key.chars().all(|ch| ch.is_ascii_alphanumeric())
    {
        return Err(shortcut_error());
    }
    let mut seen = std::collections::BTreeSet::new();
    for modifier in modifiers {
        if !matches!(*modifier, "ctrl" | "alt" | "shift" | "super") || !seen.insert(*modifier) {
            return Err(shortcut_error());
        }
    }
    let ordered: Vec<_> = ["ctrl", "alt", "shift", "super"]
        .into_iter()
        .filter(|m| seen.contains(m))
        .chain(std::iter::once(*key))
        .collect();
    Ok(Some(ordered.join("+")))
}

fn shortcut_error() -> PluginManifestError {
    PluginManifestError::Invalid(
        "shortcut must be a portable modifier chord such as ctrl+alt+f".into(),
    )
}

pub(super) fn validate_capabilities(
    protocol: ActionProtocol,
    capabilities: &[Capability],
) -> Result<(), PluginManifestError> {
    if protocol == ActionProtocol::Legacy && !capabilities.is_empty() {
        return Err(PluginManifestError::Invalid(
            "action capabilities require protocol = stdio-v1".into(),
        ));
    }
    let unique: std::collections::BTreeSet<_> = capabilities.iter().collect();
    if unique.len() != capabilities.len() {
        return Err(PluginManifestError::Invalid(
            "duplicate action capability".into(),
        ));
    }
    Ok(())
}
