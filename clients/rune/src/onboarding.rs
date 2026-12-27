//! First-run onboarding without a window: its steps and which of them show,
//! and what the phux CLI's `--json` answers say. The desk runs the commands;
//! everything read from them is parsed here, loosely, so a newer or older CLI
//! with extra or missing fields still reads.
//!
//! - `phux skill setup|status --json`: per agent
//!   `{agent, detected, skill:{path, state}, hook:{state, reason?}}`.
//! - `phux agent install-shim --all --json`: per agent `{agent, state}`.
//! - `phux server permissions [--open SERVICE] --json`: see `permissions`.
//! - `phux migrate --json --agent ID`: `{sources, agent, config_path,
//!   launched:{session?, pane?}|null, prompt_bytes}`.

use std::path::Path;

/// A pane's argv running `agent` the way a terminal would: through the
/// user's login shell, so it finds the agent and the keys set up there.
pub(crate) fn agent_argv(agent: &str) -> Vec<String> {
    let script = r#"exec "${SHELL:-/bin/sh}" -lic "$0""#;
    ["/bin/sh", "-c", script, agent].map(str::to_owned).to_vec()
}

/// An agent's name as people say it.
pub(crate) fn agent_name(id: &str) -> String {
    match id {
        "claude" => "Claude Code".to_owned(),
        "codex" => "Codex".to_owned(),
        "opencode" => "OpenCode".to_owned(),
        "pi" => "Pi".to_owned(),
        other => other.to_owned(),
    }
}

/// A new session's name, as the CLI's default names it: the folder's base
/// name with anything a selector reserves made `-`, unique among `taken`.
pub(crate) fn session_name(folder: &Path, taken: &[String]) -> String {
    let base: String = folder
        .file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned())
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect();
    let base = base.trim_matches(['-', '.']);
    let base = if base.is_empty() { "home" } else { base };
    // One more candidate than there are names: one of them is free.
    (1..=taken.len() + 1)
        .map(|n| match n {
            1 => base.to_owned(),
            n => format!("{base}-{n}"),
        })
        .find(|name| !taken.contains(name))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_named_after_the_folder() {
        let taken = vec!["james".to_owned()];
        assert_eq!(session_name(Path::new("/Users/me"), &[]), "me");
        assert_eq!(session_name(Path::new("/Users/james"), &taken), "james-2");
        assert_eq!(session_name(Path::new("/home/a b@c"), &[]), "a-b-c");
        assert_eq!(session_name(Path::new("/"), &[]), "home");
    }
}
