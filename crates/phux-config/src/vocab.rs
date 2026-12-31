//! Validation vocabulary: the canonical action and hook-event names, what a
//! hook entry can reference, and a did-you-mean suggester.
//!
//! These lists are the single source of truth; the client dispatcher and the
//! server's hook dispatcher are pinned to them by agreement tests.

use crate::Action;

/// Canonical names of every action of the terminal UI. What each does is in
/// `crates/phux/src/actions.rs`, which declares each exactly once (test-pinned).
pub const ACTION_NAMES: &[&str] = &[
    "approvals",
    "approval-review",
    "approval-decide",
    "split-pane",
    "move-pane",
    "kill-pane",
    "close-view",
    "reopen-views",
    "new-tab",
    "go-to-directory",
    "find-path",
    "insert-path",
    "answer-ask",
    "close-tab",
    "kill-session",
    "delete-empty-session",
    "organize",
    "organize-session",
    "organize-undo",
    "session-actions",
    "next-tab",
    "previous-tab",
    "last-tab",
    "select-tab",
    "move-tab",
    "move-tab-to-session",
    "rename-tab",
    "lock-tab",
    "unlock-tab",
    "rename-session",
    "focus-direction",
    "resize-pane",
    "show-help",
    "getting-started",
    "copy-mode",
    "copy-mode-key",
    "clear-selection",
    "scroll-page-up",
    "scroll-page-down",
    "scroll-half-page-up",
    "scroll-half-page-down",
    "scroll-to-top",
    "scroll-to-bottom",
    "lock-size",
    "unlock-size",
    "detach",
    "next-pane",
    "previous-pane",
    "last-pane",
    "next-split-tab",
    "previous-split-tab",
    "toggle-zoom",
    "toggle-sidebar",
    "focus-sidebar",
    "command-palette",
    "context-menu",
    "tab-picker",
    "session-picker",
    "agent-fleet",
    "fork-agent",
    "agents-filter",
    "focus-pane",
    "display-panes",
    "next-attention",
    "next-unseen",
    "mark-unseen",
    "find-in-panes",
    "find-jump",
    "jump-to-command",
    "return-from-attention",
    "navigate-back",
    "navigate-forward",
    "switch-session",
    "switch-host",
    "toggle-project-group",
    "new-session",
    "new-worktree",
    "sync-panes",
    "restore-sessions",
    "url-picker",
    "copy-pane-id",
    "copy-pane-link",
    "notify-mode",
    "copy-text",
    "answer-pick",
    "popup",
    "last-session",
    "next-session",
    "previous-session",
    "take-input",
    "give-input",
    "signal-terminal",
    "set-pane",
    "plugin-action",
    "plugin-pane",
    "reload-config",
    "extension-health",
    "settings",
    "report-bug",
    "rec-mark",
    "enter-mode",
    "exit-mode",
];

/// Older action names still accepted, each with the name it means.
///
/// tmux's word "window" for a tab, and "slot tab" for a split's tab.
/// Config key bindings, `phux config keys` filters, and the palette's
/// history may still say them; palette search finds them too.
pub const ACTION_SYNONYMS: &[(&str, &str)] = &[
    ("new-window", "new-tab"),
    ("kill-window", "close-tab"),
    ("next-window", "next-tab"),
    ("previous-window", "previous-tab"),
    ("last-window", "last-tab"),
    ("select-window", "select-tab"),
    ("move-window", "move-tab"),
    ("rename-window", "rename-tab"),
    ("lock-window", "lock-tab"),
    ("unlock-window", "unlock-tab"),
    ("window-picker", "tab-picker"),
    ("next-slot-tab", "next-split-tab"),
    ("previous-slot-tab", "previous-split-tab"),
];

/// The canonical name for action `name`: its [`ACTION_SYNONYMS`] target
/// when it is an older name, otherwise `name` unchanged.
#[must_use]
pub fn canonical_action(name: &str) -> &str {
    ACTION_SYNONYMS
        .iter()
        .find(|(old, _)| *old == name)
        .map_or(name, |(_, new)| new)
}

/// The canonical action closest to the unknown `name`, older names
/// included (`new-windoww` suggests `new-tab` by way of `new-window`).
#[must_use]
pub fn suggest_action(name: &str) -> Option<&'static str> {
    let older: Vec<&'static str> = ACTION_SYNONYMS.iter().map(|(old, _)| *old).collect();
    let candidates = [ACTION_NAMES, older.as_slice()].concat();
    did_you_mean(name, &candidates).map(canonical_action)
}

/// The older names `name` (canonical) also answers to, for references.
pub fn action_synonyms(name: &str) -> impl Iterator<Item = &'static str> + '_ {
    ACTION_SYNONYMS
        .iter()
        .filter(move |(_, new)| *new == name)
        .map(|(old, _)| *old)
}

/// Hook point: pane creation (`docs/hooks.md`).
pub const AFTER_NEW_PANE: &str = "after-new-pane";
/// Hook point: inner process exit.
pub const PANE_EXIT: &str = "pane-exit";
/// Hook point: a client changed focus to a pane.
pub const FOCUS_CHANGED: &str = "focus-changed";
/// Hook point: client attach completed.
pub const CLIENT_ATTACHED: &str = "client-attached";
/// Hook point: client detach (any reason).
pub const CLIENT_DETACHED: &str = "client-detached";
/// Hook point: a pane's derived agent state changed.
pub const AGENT_STATE_CHANGED: &str = "agent-state-changed";
/// Hook point: `phux worktree new` created a checkout. The CLI
/// fires it, since worktree creation never reaches the server.
pub const WORKTREE_CREATED: &str = "worktree-created";

/// Every valid hook event name (`docs/hooks.md`).
pub const HOOK_EVENTS: &[&str] = &[
    AFTER_NEW_PANE,
    PANE_EXIT,
    FOCUS_CHANGED,
    CLIENT_ATTACHED,
    CLIENT_DETACHED,
    AGENT_STATE_CHANGED,
    WORKTREE_CREATED,
];

/// The context keys a hook event can carry (sorted, optional keys
/// included); `None` for an unknown event. A `when` key outside the list can
/// never match.
#[must_use]
pub fn hook_context_keys(event: &str) -> Option<&'static [&'static str]> {
    Some(match event {
        AFTER_NEW_PANE => &["session", "terminal-id"],
        PANE_EXIT => &["exit-code", "terminal-id"],
        FOCUS_CHANGED => &["client-id", "terminal-id"],
        CLIENT_ATTACHED | CLIENT_DETACHED => &["client-id", "session"],
        AGENT_STATE_CHANGED => &["agent-kind", "agent-name", "from", "terminal-id", "to"],
        WORKTREE_CREATED => &["branch", "repo", "session", "worktree"],
        _ => return None,
    })
}

/// Whether a hook action can ever execute server-side.
///
/// Only `run` with a non-blank string or non-empty all-string `command`
/// does; everything else (including the deliberate `noop`) consumes the
/// event and runs nothing.
#[must_use]
pub fn hook_action_is_executable(action: &Action) -> bool {
    let Action::Parameterized(parameterized) = action else {
        return false;
    };
    if parameterized.action != "run" {
        return false;
    }
    match parameterized.args.get("command") {
        Some(toml::Value::String(command)) => !command.trim().is_empty(),
        Some(toml::Value::Array(items)) => {
            !items.is_empty() && items.iter().all(|item| item.as_str().is_some())
        }
        _ => false,
    }
}

/// The action name a hook or binding entry invokes.
#[must_use]
pub fn action_name(action: &Action) -> &str {
    match action {
        Action::Bare(name) => name,
        Action::Parameterized(parameterized) => &parameterized.action,
    }
}

/// A hook action that consumes the event yet never runs anything: anything
/// but the deliberate `noop` that [`hook_action_is_executable`] rejects.
/// Returns the action's name when dead.
#[must_use]
pub fn dead_hook_action(action: &Action) -> Option<&str> {
    let name = action_name(action);
    (name != "noop" && !hook_action_is_executable(action)).then_some(name)
}

/// The context key a `when` key tests: the key itself, or its base for a
/// `-startswith` prefix match.
#[must_use]
pub fn hook_when_key_base(key: &str) -> &str {
    key.strip_suffix("-startswith").unwrap_or(key)
}

/// The `when` keys that name no key in `context_keys` (from
/// [`hook_context_keys`]), in key order. Such a clause can never match.
pub fn unknown_hook_when_keys<'a, V>(
    context_keys: &'a [&'a str],
    when: &'a std::collections::BTreeMap<String, V>,
) -> impl Iterator<Item = &'a str> + 'a {
    when.keys()
        .map(String::as_str)
        .filter(|key| !context_keys.contains(&hook_when_key_base(key)))
}

/// Tokens a plugin `[[sidebar]]` section's `format` may name, sorted. Each
/// resolves per pane from state the TUI already holds:
///
/// - `agent`: the `phux.agent/v1` record's name;
/// - `cwd`: the working directory, `$HOME` collapsed to `~`;
/// - `exit`: the last OSC-133 command exit code;
/// - `index`: the window's `select-tab` index;
/// - `state`: the agent record's lifecycle state;
/// - `title`: the OSC window title;
/// - `window`: the window's label, as its tab shows it.
pub const SIDEBAR_TOKENS: &[&str] = &["agent", "cwd", "exit", "index", "state", "title", "window"];

/// The `{token}` names in a sidebar `format`, in order of appearance. A `{`
/// with no closing `}` is literal text.
pub fn sidebar_format_tokens(format: &str) -> impl Iterator<Item = &str> {
    let mut rest = format;
    std::iter::from_fn(move || {
        let open = rest.find('{')?;
        let after = &rest[open + 1..];
        let close = after.find('}')?;
        let token = &after[..close];
        rest = &after[close + 1..];
        Some(token)
    })
}

/// The first token in `format` outside [`SIDEBAR_TOKENS`], with a
/// did-you-mean suggestion when one is close.
#[must_use]
pub fn unknown_sidebar_token(format: &str) -> Option<(&str, Option<&'static str>)> {
    sidebar_format_tokens(format)
        .find(|token| !SIDEBAR_TOKENS.contains(token))
        .map(|token| (token, did_you_mean(token, SIDEBAR_TOKENS)))
}

/// Largest Levenshtein distance still offered as a suggestion: covers the
/// common typo shapes without suggesting for garbage.
const MAX_SUGGESTION_DISTANCE: usize = 2;

/// The closest candidate within `MAX_SUGGESTION_DISTANCE` (ties go to the
/// earlier one), e.g. `kill-pain` suggests `kill-pane`.
#[must_use]
pub fn did_you_mean<'a>(input: &str, candidates: &[&'a str]) -> Option<&'a str> {
    let mut best: Option<(usize, &'a str)> = None;
    for &candidate in candidates {
        let distance = levenshtein(input, candidate);
        if distance <= MAX_SUGGESTION_DISTANCE
            && best.is_none_or(|(best_distance, _)| distance < best_distance)
        {
            best = Some((distance, candidate));
        }
    }
    best.map(|(_, candidate)| candidate)
}

/// Levenshtein edit distance over `char`s (two-row dynamic program).
#[must_use]
pub fn levenshtein(a: &str, b: &str) -> usize {
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut cur: Vec<usize> = vec![0; b_chars.len() + 1];
    for (i, ca) in a.chars().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in b_chars.iter().enumerate() {
            let substitute = prev[j] + usize::from(ca != cb);
            let delete = prev[j + 1] + 1;
            let insert = cur[j] + 1;
            cur[j + 1] = substitute.min(delete).min(insert);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b_chars.len()]
}

#[cfg(test)]
mod tests {
    use super::{
        ACTION_NAMES, HOOK_EVENTS, SIDEBAR_TOKENS, did_you_mean, hook_action_is_executable,
        hook_context_keys, levenshtein, sidebar_format_tokens, unknown_sidebar_token,
    };

    #[test]
    fn sidebar_tokens_are_sorted_and_formats_name_them_in_order() {
        assert!(SIDEBAR_TOKENS.is_sorted());
        let tokens: Vec<&str> = sidebar_format_tokens("{window}: {title} {unclosed").collect();
        assert_eq!(tokens, ["window", "title"]);
        assert_eq!(sidebar_format_tokens("plain").count(), 0);
        assert_eq!(unknown_sidebar_token("{window} {cwd}"), None);
        assert_eq!(
            unknown_sidebar_token("{window} {titel}"),
            Some(("titel", Some("title")))
        );
        assert_eq!(
            unknown_sidebar_token("{frobnicate}"),
            Some(("frobnicate", None))
        );
        assert_eq!(unknown_sidebar_token("{}"), Some(("", None)));
    }
    use crate::Action;

    #[test]
    fn suggestions_pick_the_closest_plausible_candidate() {
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        for (input, candidates, want) in [
            ("kill-pain", ACTION_NAMES, Some("kill-pane")),
            ("detach ", ACTION_NAMES, Some("detach")),
            ("kill-pane", ACTION_NAMES, Some("kill-pane")),
            ("pane-exited", HOOK_EVENTS, Some("pane-exit")),
            ("focus-change", HOOK_EVENTS, Some("focus-changed")),
            ("frobnicate", ACTION_NAMES, None),
            ("x", ACTION_NAMES, None),
            ("on-startup", HOOK_EVENTS, None),
            ("ab", &["abc", "abd"], Some("abc")),
        ] {
            assert_eq!(did_you_mean(input, candidates), want, "{input}");
        }
    }

    #[test]
    fn every_synonym_names_a_canonical_action() {
        for &(old, new) in super::ACTION_SYNONYMS {
            assert!(ACTION_NAMES.contains(&new), "{old} -> {new}");
            assert!(!ACTION_NAMES.contains(&old), "{old} is still canonical");
            assert_eq!(super::canonical_action(old), new);
            assert!(super::action_synonyms(new).any(|name| name == old));
        }
        assert_eq!(super::canonical_action("new-tab"), "new-tab");
        assert_eq!(super::canonical_action("frobnicate"), "frobnicate");
    }

    #[test]
    fn every_hook_event_has_sorted_context_keys_and_unknowns_have_none() {
        for &event in HOOK_EVENTS {
            let keys = hook_context_keys(event).expect("known event");
            assert!(!keys.is_empty() && keys.is_sorted(), "{event}: {keys:?}");
        }
        assert_eq!(hook_context_keys("pane-exited"), None);
    }

    #[allow(clippy::expect_used, reason = "tests")]
    fn action(toml_inline: &str) -> Action {
        #[derive(serde::Deserialize)]
        struct Holder {
            action: Action,
        }
        let holder: Holder = toml::from_str(toml_inline).expect("valid action");
        holder.action
    }

    #[test]
    fn only_run_with_a_usable_command_is_executable() {
        for executable in [
            "action = { kind = \"run\", command = \"echo hi\" }",
            "action = { kind = \"run\", command = [\"say\", \"done\"] }",
        ] {
            assert!(
                hook_action_is_executable(&action(executable)),
                "{executable}"
            );
        }
        for dead in [
            "action = \"noop\"",
            "action = \"kill-pane\"",
            "action = { kind = \"message\", text = \"hi\" }",
            "action = { kind = \"run\" }",
            "action = { kind = \"run\", command = \"   \" }",
            "action = { kind = \"run\", command = [] }",
            "action = { kind = \"run\", command = 3 }",
        ] {
            assert!(!hook_action_is_executable(&action(dead)), "{dead}");
        }
    }
}
