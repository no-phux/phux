//! `[[talks]]`: programs that read what an agent and a person said, which the
//! server starts while someone looks at that.

use serde::{Deserialize, Serialize};

use super::validate::{normalize_command, normalize_id, reject_duplicate_ids};
use super::{PluginManifestError, PluginPlatform};

/// Whose conversations phux reads itself.
const OWN: &str = "opencode";

/// Most variables of the agent that a program gets.
const MOST_ENV: usize = 8;

/// One `[[talks]]` entry: how the conversations of one agent are read.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifestTalk {
    /// The agent, by the name that its sessions have in phux, as `claude`.
    pub provider: String,
    /// Optional platform override, combined with the manifest's `platforms` as
    /// for a `[[startup]]` entry.
    pub platforms: Option<Vec<PluginPlatform>>,
    /// Command argv. `phux` as the first word is the server's own program.
    pub command: Vec<String>,
    /// The variables that it gets as the agent has them.
    pub env: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RawPluginManifestTalk {
    /// The agent, by the name that its sessions have in phux, as `claude`.
    provider: String,
    #[serde(default)]
    platforms: Option<Vec<PluginPlatform>>,
    /// It speaks the Agent Client Protocol, version 1, on its input and output.
    /// `phux` as the first word is the server's own program.
    command: Vec<String>,
    /// That it only reads what was said, and starts or goes on with nothing. It
    /// has to be true: the agent's terminal has the same session open.
    only_reads: bool,
    /// Names of variables that it gets as the agent has them, such as the one
    /// that says where the agent keeps its files.
    #[serde(default)]
    env: Vec<String>,
}

pub(super) fn normalize(
    raw: Vec<RawPluginManifestTalk>,
) -> Result<Vec<PluginManifestTalk>, PluginManifestError> {
    let all = raw.into_iter().map(normalize_one);
    let all = all.collect::<Result<Vec<_>, _>>()?;
    reject_duplicate_ids(all.iter().map(|one| one.provider.as_str()), "plugin talk")?;
    Ok(all)
}

fn normalize_one(raw: RawPluginManifestTalk) -> Result<PluginManifestTalk, PluginManifestError> {
    let provider = normalize_id(&raw.provider, false, "plugin talk provider")?;
    let wrong = |why: String| {
        Err(PluginManifestError::Invalid(format!(
            "plugin talk {provider}: {why}"
        )))
    };
    if provider == OWN {
        return wrong("phux reads these conversations itself".to_owned());
    }
    if !raw.only_reads {
        let why = "only_reads has to be true: the agent's terminal has the same session open";
        return wrong(why.to_owned());
    }
    if raw.env.len() > MOST_ENV {
        return wrong(format!("env has more than {MOST_ENV} names"));
    }
    if let Some(name) = raw.env.iter().find(|name| !is_variable(name)) {
        let name = phux_protocol::text::quoted(name);
        return wrong(format!("{name} is no variable that it can get"));
    }
    Ok(PluginManifestTalk {
        platforms: raw.platforms,
        command: normalize_command(&raw.command)?,
        env: raw.env,
        provider,
    })
}

fn is_variable(name: &str) -> bool {
    !name.starts_with("PHUX_")
        && name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(entry: &str) -> Result<Vec<PluginManifestTalk>, String> {
        #[derive(Deserialize)]
        struct Manifest {
            talks: Vec<RawPluginManifestTalk>,
        }
        let read: Manifest = toml::from_str(entry).map_err(|why| why.to_string())?;
        normalize(read.talks).map_err(|why| why.to_string())
    }

    fn entry(provider: &str, rest: &str) -> String {
        format!(
            "[[talks]]\nprovider = \"{provider}\"\ncommand = [\"reads\"]\nonly_reads = true\n{rest}\n"
        )
    }

    #[test]
    fn a_talk_says_whose_it_is() -> Result<(), String> {
        let all = read(&entry("claude", "env = [\"CLAUDE_CONFIG_DIR\"]"))?;
        let [one] = &all[..] else {
            return Err(format!("{all:?}"));
        };
        assert_eq!(
            (one.provider.as_str(), &one.command[..]),
            ("claude", &["reads".to_owned()][..])
        );
        assert_eq!(one.env, ["CLAUDE_CONFIG_DIR"]);
        Ok(())
    }

    #[test]
    fn what_no_talk_can_be_is_refused() {
        let why =
            |provider: &str, rest: &str| read(&entry(provider, rest)).err().unwrap_or_default();
        assert!(why("opencode", "").contains("itself"));
        assert!(!why("", "").is_empty());
        assert!(why("a", "env = [\"A=B\"]").contains("no variable"));
        assert!(why("a", "env = [\"PHUX_SOCKET\"]").contains("no variable"));
        assert!(why("a", &format!("env = {:?}", ["A"; 9])).contains("more than 8"));
        assert!(!why("a", "x = 1").is_empty());
        assert!(read(&entry("a", "").repeat(2)).is_err());
        let held = read(&entry("a", "").replace("true", "false"));
        assert!(held.is_err_and(|why| why.contains("same session open")));
        assert!(read(&entry("a", "").replace("only_reads = true", "")).is_err());
    }
}
