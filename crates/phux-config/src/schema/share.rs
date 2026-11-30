//! `[share]`: named folders the server serves to its owner.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// `[share]`: one switch and the folders it serves (`docs/share.md`).
///
/// On by default, so the server advertises `SHARE`. `enabled = false`
/// clears that advertisement and answers the command `UNAVAILABLE`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ShareCfg {
    /// Serve `phux share`. On, the server advertises `SHARE`. Off, nothing
    /// is advertised and every `SHARE` command is `UNAVAILABLE`.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// The folders. Each `name` is the name a command uses.
    pub entries: Vec<ShareEntry>,
}

const fn default_enabled() -> bool {
    true
}

impl Default for ShareCfg {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
            entries: Vec::new(),
        }
    }
}

/// One folder, `[[share.entries]]`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShareEntry {
    /// The name commands use. Letters, digits, `_`, and `-`, at most 64
    /// characters, starting with a letter or digit.
    pub name: String,
    /// The directory. `~` is this user's home. The home directory and its
    /// parents, `/`, system directories, and anything inside a `.git`
    /// directory are refused.
    pub path: String,
}

/// Whether `name` can be a share name and a database file name.
#[must_use]
pub fn valid_share_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    name.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Expand a leading `~` or `$HOME` and check the share root.
///
/// # Errors
///
/// A string naming why the path is refused.
pub fn resolve_share_root(text: &str) -> Result<PathBuf, String> {
    let expanded = expand_home(text)?;
    let candidate = if expanded.exists() {
        expanded
            .canonicalize()
            .map_err(|error| format!("could not resolve {}: {error}", expanded.display()))?
    } else {
        expanded
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    phux_protocol::share::path::validate_share_root(&candidate, home.as_deref())
        .map_err(|error| error.to_string())?;
    Ok(candidate)
}

fn expand_home(text: &str) -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME");
    if text == "~" || text == "$HOME" {
        return home
            .map(PathBuf::from)
            .ok_or_else(|| "HOME is not set".to_owned());
    }
    if let Some(rest) = text
        .strip_prefix("~/")
        .or_else(|| text.strip_prefix("$HOME/"))
    {
        let mut path = home
            .map(PathBuf::from)
            .ok_or_else(|| "HOME is not set".to_owned())?;
        path.push(rest);
        return Ok(path);
    }
    Ok(PathBuf::from(text))
}

#[cfg(test)]
mod tests {

    #[test]
    fn an_older_config_drops_uplink_credentials_when_it_sees_share() {
        // `Config`, `UplinkConfigEntry`, and the workload `RegistryRecord`
        // use `deny_unknown_fields`. An older build that does not know
        // `[share]` fails the whole file, so the uplink key is not loaded.
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Older {
            #[serde(default)]
            uplink: Vec<crate::UplinkConfigEntry>,
        }
        let text = r#"
            [share]
            enabled = true

            [[uplink]]
            name = "hub"
            hub = "hub.example:8788"
            ca-fingerprint = "sha256:ab"
            client-cert = "/certs/client.pem"
            client-key = "/certs/client.key"
        "#;
        if let Ok(older) = toml::from_str::<Older>(text) {
            panic!("loaded {} uplink credentials", older.uplink.len());
        }
    }

    #[test]
    fn an_unknown_field_on_an_uplink_entry_is_refused() {
        let text = r#"
            [[uplink]]
            name = "hub"
            hub = "hub.example:8788"
            ca-fingerprint = "sha256:ab"
            client-cert = "/certs/client.pem"
            client-key = "/certs/client.key"
            share = true
        "#;
        assert!(crate::parse_str(text, std::path::Path::new("config.toml")).is_err());
    }

    #[test]
    fn share_is_on_unless_the_config_turns_it_off() {
        assert!(crate::ShareCfg::default().enabled);
        let on =
            crate::parse_with_defaults("", std::path::Path::new("config.toml")).expect("defaults");
        assert!(on.share.enabled);
        assert!(on.share.entries.is_empty());
        let off = crate::parse_with_defaults(
            "[share]\nenabled = false\n",
            std::path::Path::new("config.toml"),
        )
        .expect("explicit off");
        assert!(!off.share.enabled);
    }
}
