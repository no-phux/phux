//! `min_phux_version` and `rex_api` gates, enforced by
//! [`super::load_plugin_manifest`] so every consumer that loads a manifest
//! (install, update, validate, the server, every client) is covered.

use super::PluginManifestError;

/// The phux version manifests are gated against (the shared workspace
/// version).
pub const CURRENT_PHUX_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Reject a manifest whose `min_phux_version` is newer than `current`,
/// naming both versions.
pub(super) fn enforce_min_phux_version(
    plugin_id: &str,
    min_phux_version: &str,
    current: &str,
) -> Result<(), PluginManifestError> {
    let min = parse_version(min_phux_version).ok_or_else(|| {
        PluginManifestError::Invalid(format!(
            "plugin {plugin_id} declares malformed min_phux_version \
             {} (expected a dotted numeric version like 0.1.0)",
            phux_protocol::text::quoted(min_phux_version)
        ))
    })?;
    let have = parse_version(current).ok_or_else(|| {
        PluginManifestError::Invalid(format!(
            "current phux version {} is not a dotted numeric version",
            phux_protocol::text::quoted(current)
        ))
    })?;
    if min > have {
        return Err(PluginManifestError::Invalid(format!(
            "plugin {plugin_id} requires phux >= {min_phux_version}, \
             but this is phux {current}"
        )));
    }
    Ok(())
}

/// The revision of the Rex-compatible Lua API (`docs/lua.md`) phux runs.
///
/// A manifest's `rex_api` names the revision its Lua was written for, as a
/// Rex `rex-plugin.toml` does. Bump it when a Lua plugin written
/// for the new API would misbehave on the old one; `phux_lua::API_REVISION`
/// is the same number.
pub const CURRENT_REX_API: u32 = 1;

/// The oldest `rex_api` this phux still runs. Raise it, with a note in
/// `docs/lua.md`, only when the API drops something an older plugin uses.
pub const OLDEST_REX_API: u32 = 1;

/// Reject a manifest whose `rex_api` is outside `oldest..=current`, naming
/// the revision it needs and the ones this phux runs.
pub(super) fn enforce_rex_api(
    plugin_id: &str,
    rex_api: u32,
    oldest: u32,
    current: u32,
) -> Result<(), PluginManifestError> {
    if rex_api > current {
        return Err(PluginManifestError::Invalid(format!(
            "plugin {plugin_id} needs Lua API revision {rex_api} (rex_api), but this phux \
             runs revision {current}; upgrade phux"
        )));
    }
    if rex_api < oldest {
        return Err(PluginManifestError::Invalid(format!(
            "plugin {plugin_id} was written for Lua API revision {rex_api} (rex_api), but this \
             phux runs revisions {oldest} to {current}; update the plugin"
        )));
    }
    Ok(())
}

/// Parse `"X"`, `"X.Y"`, or `"X.Y.Z"` (missing components are zero).
pub(crate) fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = [0_u64; 3];
    let mut count = 0;
    for part in text.trim().split('.') {
        if count == parts.len() || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts[count] = part.parse().ok()?;
        count += 1;
    }
    (count > 0).then_some(parts.into())
}

#[cfg(test)]
mod tests {
    use super::{enforce_rex_api, parse_version};

    #[test]
    fn rex_api_runs_only_the_revisions_this_phux_has() {
        assert!(enforce_rex_api("p", 2, 2, 3).is_ok());
        assert!(enforce_rex_api("p", 3, 2, 3).is_ok());
        let newer = enforce_rex_api("p", 4, 2, 3).unwrap_err().to_string();
        assert!(
            newer.contains("needs Lua API revision 4") && newer.contains("upgrade phux"),
            "{newer}"
        );
        let older = enforce_rex_api("p", 1, 2, 3).unwrap_err().to_string();
        assert!(
            older.contains("revisions 2 to 3") && older.contains("update the plugin"),
            "{older}"
        );
    }

    #[test]
    fn versions_parse_as_one_to_three_numeric_components() {
        assert_eq!(parse_version("1"), Some((1, 0, 0)));
        assert_eq!(parse_version("0.2"), Some((0, 2, 0)));
        assert_eq!(parse_version(" 1.2.3 "), Some((1, 2, 3)));
        for bad in ["", ".", "1.", ".1", "1.2.3.4", "abc", "1.x", "1.2-rc1"] {
            assert_eq!(parse_version(bad), None, "{bad:?}");
        }
    }
}
