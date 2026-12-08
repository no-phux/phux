//! The retired layout nouns user-facing prose no longer says.
//!
//! These are the old names for a tab (window, group) and a pane (member, a
//! capitalised Terminal). The lists mirror `tokens/src/vocabulary.json`'s `retired` block
//! (test-pinned), which the docs gate reads too, so the CLI help, the MCP
//! tool text, the action table and the user docs hold one vocabulary.

/// Old names matched in any case, each with the word to use instead.
pub const RETIRED_WORDS: &[(&str, &str)] = &[
    ("window", "tab"),
    ("windows", "tabs"),
    ("group", "tab"),
    ("groups", "tabs"),
    ("member", "pane"),
    ("members", "panes"),
];

/// Old names matched only as written (a lowercase terminal is what a user
/// types into).
pub const RETIRED_EXACT: &[(&str, &str)] = &[("Terminal", "pane"), ("Terminals", "panes")];

/// Old multi-word names matched anywhere, in any case.
pub const RETIRED_PHRASES: &[(&str, &str)] = &[("slot tab", "split tab")];

/// Names that, as written, are another thing: the operating system and
/// its terminal app.
pub const PROPER_NAMES: &[&str] = &["Windows Terminal", "Windows"];

/// Phrases where a window or group is another thing (the operating
/// system's window, a sidebar's project group), skipped in any case.
pub const ALLOWED_PHRASES: &[&str] = &[
    "process group",
    "project group",
    "window or display",
    "window or a display",
    "windows and displays",
    "windows, and displays",
    "window, or display",
    "displays and windows",
    "native terminal window",
    "native window",
    "terminal window",
    "no window on screen",
    "app's window",
    "app window",
    "browser window",
    "the window as",
    "window id",
    "mirrored window",
    "window surface",
    "window manager",
    "terminal ui",
    "terminal.app",
];

/// The retired names `prose` uses outside backtick code spans.
///
/// They come in order of appearance, each as `"old" (say new)`. Words split on anything but
/// letters, digits, `_` and `-`, so `new-window` or `window-size` is a
/// different word.
#[must_use]
pub fn old_names(prose: &str) -> Vec<String> {
    let text = masked(&without_code_spans(prose));
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    for word in words(&lower) {
        if let Some((old, new)) = RETIRED_WORDS.iter().find(|(old, _)| *old == word) {
            found.push(format!("{old:?} (say {new})"));
        }
    }
    for word in words(&text) {
        if let Some((old, new)) = RETIRED_EXACT.iter().find(|(old, _)| *old == word) {
            found.push(format!("{old:?} (say {new})"));
        }
    }
    for (old, new) in RETIRED_PHRASES {
        if lower.contains(old) {
            found.push(format!("{old:?} (say {new})"));
        }
    }
    found
}

/// `text` with every backtick code span blanked: literal syntax such as
/// `group:ID` or `new-window` names something; it is not prose.
fn without_code_spans(text: &str) -> String {
    let mut in_code = false;
    text.chars()
        .map(|c| {
            if c == '`' {
                in_code = !in_code;
                ' '
            } else if in_code {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// `text` with each [`PROPER_NAMES`] word (as written) and each
/// [`ALLOWED_PHRASES`] occurrence (any ASCII case) blanked. Lowercasing
/// ASCII keeps byte offsets, so the spans line up.
fn masked(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut bytes = text.as_bytes().to_vec();
    let boundary = |at: Option<&u8>| at.is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'-');
    for name in PROPER_NAMES {
        for (at, _) in text.match_indices(name) {
            let end = at + name.len();
            if boundary(at.checked_sub(1).and_then(|i| text.as_bytes().get(i)))
                && boundary(text.as_bytes().get(end))
            {
                bytes[at..end].fill(b' ');
            }
        }
    }
    for phrase in ALLOWED_PHRASES {
        for (at, _) in lower.match_indices(phrase) {
            bytes[at..at + phrase.len()].fill(b' ');
        }
    }
    // Only ASCII bytes were replaced, and only whole ASCII phrases.
    String::from_utf8(bytes).unwrap_or_default()
}

/// The words of `text`, split on anything but letters, digits, `_`, `-`.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|word| !word.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_names_skip_code_spans_and_allowed_phrases() {
        assert_eq!(old_names("Open a new window"), [r#""window" (say tab)"#]);
        assert_eq!(
            old_names("Members of the Group; each Terminal"),
            [
                r#""members" (say panes)"#,
                r#""group" (say tab)"#,
                r#""Terminal" (say pane)"#
            ]
        );
        assert_eq!(
            old_names("Show the slot tab"),
            [r#""slot tab" (say split tab)"#]
        );
        for clean in [
            "Run `new-window` or `group:ID`",
            "Signal the process group",
            "The Terminal UI and the app window",
            "a terminal you type into",
            "set window-size and new-window",
            "Close a tab or a pane",
            "Install it on Windows (WSL)",
        ] {
            assert!(
                old_names(clean).is_empty(),
                "{clean}: {:?}",
                old_names(clean)
            );
        }
    }

    /// The lists are `vocabulary.json`'s `retired` block, which the docs
    /// gate reads directly.
    #[test]
    fn lists_match_the_vocabulary_tokens() {
        let json: serde_json::Value =
            serde_json::from_str(include_str!("../tokens/src/vocabulary.json")).expect("json");
        let retired = &json["retired"];
        let pairs = |key: &str| -> Vec<(String, String)> {
            retired[key]
                .as_object()
                .expect(key)
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().expect("word").to_owned()))
                .collect()
        };
        let mine = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            let mut out: Vec<_> = list
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            out.sort();
            out
        };
        let sorted = |mut v: Vec<(String, String)>| {
            v.sort();
            v
        };
        assert_eq!(sorted(pairs("words")), mine(RETIRED_WORDS));
        assert_eq!(sorted(pairs("exact")), mine(RETIRED_EXACT));
        assert_eq!(sorted(pairs("phrases")), mine(RETIRED_PHRASES));
        let allowed: Vec<&str> = retired["allowed"]
            .as_array()
            .expect("allowed")
            .iter()
            .map(|v| v.as_str().expect("phrase"))
            .collect();
        assert_eq!(allowed, ALLOWED_PHRASES);
        let proper: Vec<&str> = retired["proper"]
            .as_array()
            .expect("proper")
            .iter()
            .map(|v| v.as_str().expect("name"))
            .collect();
        assert_eq!(proper, PROPER_NAMES);
    }
}
