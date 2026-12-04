//! How reports name an agent kind: the optional `[identity]` table of its
//! manifest.
//!
//! ```toml
//! [identity]
//! family = "codex"        # `agent.kind` in `phux agent list --json`
//! label = "Codex"         # the name shown when guessing without a record
//! screen-token = "codex"  # a screen or title substring that names it
//! title-words = ["codex"] # consecutive whole title words that name it
//! priority = 50           # guess order, higher first
//! ```
//!
//! Identity is not detection: it loads from the built-in and override
//! manifests even with `PHUX_AGENT_DETECT=0`, and an override manifest
//! without an `[identity]` table keeps the built-in one. A manifest that
//! fails to load is ignored here as it is by the detector.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::rules::{ManifestSpec, RuleSet, manifest_texts};

/// Families the projection reserves for identities that are not one kind.
const RESERVED_FAMILIES: [&str; 3] = ["plugin", "declared", "unknown"];

/// Most title words one identity may require.
const MAX_TITLE_WORDS: usize = 8;

/// Longest family, label, or token, in bytes.
const MAX_IDENTITY_BYTES: usize = 64;

/// A manifest's `[identity]` table, as written in TOML.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(crate) struct IdentitySpec {
    #[serde(default)]
    family: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    screen_token: Option<String>,
    #[serde(default)]
    title_words: Vec<String>,
    #[serde(default)]
    priority: i32,
}

/// One agent kind's identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The manifest kind slug (`cursor-agent`).
    pub kind: String,
    /// The `agent.kind` spelling reports use (`cursor_agent`); `None`
    /// reports the kind as `declared`.
    pub family: Option<String>,
    /// The display name for a guessed identity (`Cursor Agent`).
    pub label: String,
    /// Lowercase substring of a pane's title and screen that names the kind.
    pub screen_token: Option<String>,
    /// Lowercase consecutive whole words of a pane's title that name it.
    pub title_words: Vec<String>,
    /// Guess order across kinds, higher first.
    pub priority: i32,
}

/// Every loaded identity, highest `priority` first, then by kind.
#[must_use]
pub fn all() -> &'static [Identity] {
    static IDENTITIES: std::sync::OnceLock<Vec<Identity>> = std::sync::OnceLock::new();
    IDENTITIES.get_or_init(|| build(manifest_texts()))
}

/// The `agent.kind` family of `kind`, when its manifest declares one.
#[must_use]
pub fn family(kind: &str) -> Option<&'static str> {
    all()
        .iter()
        .find(|identity| identity.kind == kind)
        .and_then(|identity| identity.family.as_deref())
}

/// Fold manifest sources, in load order, into the identity table.
pub(crate) fn build(sources: Vec<(String, String)>) -> Vec<Identity> {
    let mut by_kind: BTreeMap<String, Identity> = BTreeMap::new();
    for (_, text) in sources {
        let Ok(spec) = toml::from_str::<ManifestSpec>(&text) else {
            continue;
        };
        if RuleSet::default().install(spec.clone()).is_err() {
            continue;
        }
        let Some(identity) = spec
            .identity
            .as_ref()
            .and_then(|table| compile(&spec, table))
        else {
            continue;
        };
        by_kind.insert(identity.kind.clone(), identity);
    }
    let mut out: Vec<Identity> = by_kind.into_values().collect();
    out.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then_with(|| a.kind.cmp(&b.kind))
    });
    out
}

/// A validated identity, or `None` when any field is unusable.
fn compile(spec: &ManifestSpec, table: &IdentitySpec) -> Option<Identity> {
    let bounded = |text: &str| !text.trim().is_empty() && text.len() <= MAX_IDENTITY_BYTES;
    let family = match table.family.as_deref() {
        None => None,
        Some(family)
            if bounded(family)
                && !RESERVED_FAMILIES.contains(&family)
                && family
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') =>
        {
            Some(family.to_owned())
        }
        Some(_) => return None,
    };
    let label = table
        .label
        .clone()
        .or_else(|| spec.name.clone())
        .unwrap_or_else(|| spec.kind.clone());
    let screen_token = match table.screen_token.as_deref() {
        None => None,
        Some(token) if bounded(token) => Some(token.to_lowercase()),
        Some(_) => return None,
    };
    let words_ok = table.title_words.len() <= MAX_TITLE_WORDS
        && table
            .title_words
            .iter()
            .all(|word| bounded(word) && word.chars().all(char::is_alphanumeric));
    if !bounded(&label) || !words_ok {
        return None;
    }
    Some(Identity {
        kind: spec.kind.clone(),
        family,
        label,
        screen_token,
        title_words: table.title_words.iter().map(|w| w.to_lowercase()).collect(),
        priority: table.priority,
    })
}

#[cfg(test)]
mod tests {
    use super::build;

    fn source(text: &str) -> (String, String) {
        ("test".to_owned(), text.to_owned())
    }

    #[test]
    fn identities_order_by_priority_and_overrides_keep_the_builtin_table() {
        let built = build(vec![
            source(
                "kind = 'a'\nbinaries = ['a']\n[identity]\nfamily = 'a_a'\nlabel = 'A'\npriority = 1\n",
            ),
            source(
                "kind = 'b'\nname = 'Bee'\nbinaries = ['b']\n[identity]\nscreen-token = 'BEE'\npriority = 2\n",
            ),
            // A repair without `[identity]` keeps the table above.
            source("kind = 'a'\nbinaries = ['a2']\n"),
            // A broken manifest and an invalid identity change nothing.
            source(
                "kind = 'b'\nbinaries = ['b']\n[[rules]]\nid = 'x'\nregion = 'title'\nmatch = { regex = '(' }\n",
            ),
            source("kind = 'a'\nbinaries = ['a']\n[identity]\nfamily = 'declared'\n"),
            source("kind = 'c'\nbinaries = ['c']\n[identity]\ntitle-words = ['two words']\n"),
        ]);
        let kinds: Vec<&str> = built.iter().map(|i| i.kind.as_str()).collect();
        assert_eq!(kinds, ["b", "a"]);
        assert_eq!(built[0].label, "Bee", "label defaults to the manifest name");
        assert_eq!(built[0].screen_token.as_deref(), Some("bee"));
        assert_eq!(built[0].family, None);
        assert_eq!(built[1].family.as_deref(), Some("a_a"));
    }

    /// The shipped manifests carry the vocabulary `agent list --json` has
    /// always reported; fx has a manifest but no family.
    #[test]
    fn builtin_families_are_the_shipped_json_vocabulary() {
        let built = build(
            crate::rules::BUILTIN_MANIFESTS
                .iter()
                .map(|(kind, text)| ((*kind).to_owned(), (*text).to_owned()))
                .collect(),
        );
        let family = |kind: &str| {
            built
                .iter()
                .find(|identity| identity.kind == kind)
                .and_then(|identity| identity.family.clone())
        };
        for (kind, want) in [
            ("codex", Some("codex")),
            ("claude", Some("claude")),
            ("opencode", Some("open_code")),
            ("pi", Some("pi")),
            ("omp", Some("omp")),
            ("grok", Some("grok")),
            ("amp", Some("amp")),
            ("cursor-agent", Some("cursor_agent")),
            ("gemini", Some("gemini")),
            ("goose", Some("goose")),
            ("aider", Some("aider")),
            ("fx", None),
        ] {
            assert_eq!(family(kind).as_deref(), want, "{kind}");
        }
        let guessed: Vec<(&str, &str)> = built
            .iter()
            .filter(|i| i.screen_token.is_some() || !i.title_words.is_empty())
            .map(|i| (i.kind.as_str(), i.label.as_str()))
            .collect();
        assert_eq!(
            guessed,
            [
                ("codex", "Codex"),
                ("claude", "Claude"),
                ("grok", "Grok"),
                ("amp", "Amp"),
                ("cursor-agent", "Cursor Agent"),
            ]
        );
    }
}
