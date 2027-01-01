//! `[[creators]]`: programs that make tiles, which the server starts when one
//! is asked for.

use phux_protocol::v2::host::open::Opens;
use phux_protocol::v2::{CreatorName, FlavorName};
use serde::{Deserialize, Serialize};

use super::validate::{normalize_command, reject_duplicate_ids};
use super::{PluginManifestError, PluginPlatform};

/// Names that begin so are for what is part of the server.
const RESERVED: &str = "phux.";

/// One `[[creators]]` entry: a program that is a creator, and what it opens.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestCreator {
    /// The name that it registers under at the server.
    pub name: String,
    /// Optional platform override, combined with the manifest's `platforms` as
    /// for a `[[startup]]` entry.
    pub platforms: Option<Vec<PluginPlatform>>,
    /// Command argv. `phux` as the first word is the server's own program.
    pub command: Vec<String>,
    /// The addresses and formats that its flavors open.
    pub opens: Vec<Opens>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RawPluginManifestCreator {
    /// The name that it registers under at the server, such as
    /// `com.example.board`. `phux.` is for what is part of the server.
    name: String,
    #[serde(default)]
    platforms: Option<Vec<PluginPlatform>>,
    /// `phux` as the first word is the server's own program.
    command: Vec<String>,
    /// The addresses and formats that its flavors open. The first plugin that
    /// offers one gets it.
    #[serde(default)]
    opens: Vec<RawOpens>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawOpens {
    /// Which of the creator's flavors.
    flavor: String,
    /// The schemes of the addresses that it goes to, such as `https`.
    #[serde(default)]
    schemes: Vec<String>,
    /// The formats that it shows, such as `text/markdown`. An HTML page that is
    /// to have no network is `text/html;network=none`.
    #[serde(default)]
    formats: Vec<String>,
}

pub(super) fn normalize(
    raw: Vec<RawPluginManifestCreator>,
) -> Result<Vec<PluginManifestCreator>, PluginManifestError> {
    let all = raw.into_iter().map(normalize_one);
    let all = all.collect::<Result<Vec<_>, _>>()?;
    reject_duplicate_ids(all.iter().map(|one| one.name.as_str()), "plugin creator")?;
    Ok(all)
}

fn normalize_one(
    raw: RawPluginManifestCreator,
) -> Result<PluginManifestCreator, PluginManifestError> {
    let quoted = phux_protocol::text::quoted(&raw.name);
    let wrong =
        |why: &str| PluginManifestError::Invalid(format!("plugin creator name {quoted}: {why}"));
    let name = CreatorName::new(raw.name.trim()).map_err(|why| wrong(&why.to_string()))?;
    if name.as_str().starts_with(RESERVED) {
        return Err(wrong("names with `phux.` are for what is part of phux"));
    }
    let opens = raw.opens.into_iter().map(|opens| {
        let schemes = opens
            .schemes
            .iter()
            .map(|scheme| scheme.to_ascii_lowercase());
        let schemes: Vec<_> = schemes.collect();
        if let Some(scheme) = schemes.iter().find(|scheme| !is_scheme(scheme)) {
            let scheme = phux_protocol::text::quoted(scheme);
            let why = format!("{scheme} is no scheme; `https` is one, without `://`");
            return Err(wrong(&why));
        }
        Ok(Opens {
            flavor: FlavorName::new(opens.flavor).map_err(|why| wrong(&why.to_string()))?,
            schemes,
            formats: opens.formats,
        })
    });
    let opens = opens.collect::<Result<_, _>>()?;
    Ok(PluginManifestCreator {
        name: name.to_string(),
        platforms: raw.platforms,
        command: normalize_command(&raw.command)?,
        opens,
    })
}

fn is_scheme(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(entry: &str) -> Result<Vec<PluginManifestCreator>, String> {
        #[derive(Deserialize)]
        struct Manifest {
            creators: Vec<RawPluginManifestCreator>,
        }
        let read: Manifest = toml::from_str(entry).map_err(|why| why.to_string())?;
        normalize(read.creators).map_err(|why| why.to_string())
    }

    #[test]
    fn a_creator_says_what_it_opens() -> Result<(), String> {
        let all = read(
            "[[creators]]\nname = \"com.example.gemini\"\ncommand = [\"gem\"]\n\
             opens = [{ flavor = \"capsule\", schemes = [\"Gemini\"] }]\n",
        )?;
        let [one] = &all[..] else {
            return Err(format!("{all:?}"));
        };
        assert_eq!(one.opens[0].schemes, ["gemini"]);
        assert!(one.opens[0].formats.is_empty());
        Ok(())
    }

    #[test]
    fn what_no_creator_can_be_is_refused() {
        let entry = |name: &str, rest: &str| {
            read(&format!(
                "[[creators]]\nname = \"{name}\"\ncommand = [\"gem\"]\n{rest}\n"
            ))
        };
        let opens =
            |scheme: &str| format!("opens = [{{ flavor = \"a\", schemes = [\"{scheme}\"] }}]");
        assert!(entry("com.example.a", "").is_ok());
        assert!(entry("phux.terminal", "").is_err_and(|why| why.contains("part of phux")));
        assert!(entry("not a name", "").is_err());
        assert!(
            entry("com.example.a", &opens("https://")).is_err_and(|why| why.contains("no scheme"))
        );
        assert!(entry("com.example.a", "x = 1").is_err());
        let twice = "[[creators]]\nname = \"a.b\"\ncommand = [\"gem\"]\n".repeat(2);
        assert!(read(&twice).is_err());
    }
}
