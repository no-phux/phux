//! Environment a pane child must not inherit from the server, declared by a
//! built-in manifest's `scrub-env` (`["CLAUDE_CODE_*", "CLAUDECODE"]`).
//!
//! An agent that started the server leaves its own markers in the server's
//! environment; a pane that inherited them would run that agent as a nested
//! session. Only the built-in manifests contribute, regardless of
//! `PHUX_AGENT_DETECT` or the override directory: pane environment hygiene
//! is not a detection setting.

use crate::rules::{BUILTIN_MANIFESTS, ManifestSpec};

/// Whether `key` is one a built-in manifest scrubs from pane environments.
/// A pattern ending in `*` matches by prefix; any other matches exactly.
#[must_use]
pub fn is_scrubbed(key: &str) -> bool {
    patterns().iter().any(|pattern| matches(pattern, key))
}

fn matches(pattern: &str, key: &str) -> bool {
    pattern
        .strip_suffix('*')
        .map_or(pattern == key, |prefix| key.starts_with(prefix))
}

/// Every built-in `scrub-env` pattern, parsed once. A bare `*` is ignored:
/// it would strip the whole environment.
fn patterns() -> &'static [String] {
    static PATTERNS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    PATTERNS.get_or_init(|| {
        BUILTIN_MANIFESTS
            .iter()
            .filter_map(|(_, text)| toml::from_str::<ManifestSpec>(text).ok())
            .flat_map(|spec| spec.scrub_env)
            .filter(|pattern| !pattern.is_empty() && pattern != "*")
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::{is_scrubbed, matches};

    #[test]
    fn claude_code_markers_are_scrubbed_and_nothing_else() {
        for key in [
            "CLAUDE_CODE_CHILD_SESSION",
            "CLAUDE_CODE_SESSION_ID",
            "CLAUDECODE",
        ] {
            assert!(is_scrubbed(key), "{key}");
        }
        for key in [
            "PATH",
            "HOME",
            "CLAUDE",
            "CLAUDECODE_X",
            "CLAUDE_CONFIG_DIR",
            "claude_code_x",
        ] {
            assert!(!is_scrubbed(key), "{key}");
        }
        assert!(matches("A_*", "A_") && !matches("A", "AB"));
    }
}
