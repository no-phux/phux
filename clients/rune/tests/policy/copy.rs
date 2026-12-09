//! The copy policy: what Rune says to people (docs/cli-style.md, "Words"
//! and "Errors").
//!
//! It reads the string literals handed to the places words reach a person
//! (a toast, a button, a label, a tooltip, a heading, a command's title, a
//! setting's detail) in every non-test file under `src/`, and the literals
//! of a `let` the same function hands to one (`let why = format!(..);`
//! then `say(.., why)`), and fails on:
//!
//! - Rust `Debug` text (`{:?}`, `{name:?}`): quote a value with
//!   `phux_protocol::text::quoted` or say it in words.
//! - Protocol and implementation jargon (`incarnation`, `receipt`,
//!   `settle`, ...) and raw `snake_case` codes: tell the story plainly.
//! - "terminal" for a pane, outside the names that mean the screen you type
//!   into (Find in Terminal, the Terminal settings, the quick terminal).
//! - "machine" for a host: another computer running phux is a host.
//! - "No Results" in title case: the empty state is "No results".
//!
//! Each failure is named by file and line. Plugin diagnostics are exempt:
//! they speak to extension authors in Extension Diagnostics, in the
//! manifest's own terms.

use std::path::Path;

use super::shape::rust::{group_end, production, tokens_and_strings};
use super::style::{is_test, sources};

/// Calls whose string arguments a person reads.
const CALLS: &[&str] = &[
    "say",
    "offer",
    "offer_keyed",
    "fail",
    "label",
    "help",
    "placeholder",
    "heading",
    "empty_state",
    "refused",
    "text",
    // A layout change that didn't finish says its reason in a toast.
    "abandon_layout",
    // A failure or a reason, which a toast or a status line says.
    "Err",
    "Some",
];

/// The views: every literal in them is something a person reads, apart from
/// element keys ([`code`]).
const VIEWS: &[&str] = &["src/ui.rs", "src/ui/"];

/// Constructors whose string arguments a person reads, as `Type::new`.
const NEW: &[&str] = &["Act", "Button", "Dialog"];

/// Struct fields whose string value a person reads.
const FIELDS: &[&str] = &["title", "detail"];

/// Extension-author diagnostics, in the plugin manifest's own words.
const EXEMPT: &[&str] = &["src/features/plugins/", "src/desk/plugin_actions/"];

/// Words from the protocol and the implementation, not the person's model.
const JARGON: &[&str] = &[
    "incarnation",
    "receipt",
    "receipts",
    "courier",
    "settle",
    "settled",
    "publication",
    "epoch",
    "continuity",
    "admitted",
    "scope",
    "execution",
];

/// Where "terminal" names the screen you type into, not a pane: the
/// settings category, the find and screenshot commands, the quick terminal,
/// the terminal UI (phux's TUI), and the phone's way back to the screen.
const TERMINAL_NAMES: &[&str] = &[
    "find in terminal",
    "screenshot to terminal",
    "just the terminal ui",
    "terminal ui",
    "quick terminal",
    "back to terminal",
    "message terminal",
    "terminal message",
    "terminal keyboard",
    "terminal font",
    "terminal text",
    "terminal preview",
    "terminal's font",
    "interface and terminal",
    // The macOS app a command line is pasted into.
    "into terminal",
];

/// Whether `literal` is a name for code rather than words: an element key
/// (`machine-switch-{name}`), a JSON field (`current_version`), an icon or
/// a role. Words have a space or a capital outside a format hole.
fn code(literal: &str) -> bool {
    (strip(literal, false).chars()).all(|c| !c.is_whitespace() && !c.is_uppercase())
}

/// The problems with one piece of copy, as short reasons.
fn faults(copy: &str) -> Vec<String> {
    // The terminal grid's own label, and the Settings category: the screen.
    if code(copy) || copy == "Terminal" {
        return Vec::new();
    }
    let words = prose(copy);
    let mut faults = Vec::new();
    if debug(copy) {
        faults.push(DEBUG.to_owned());
    }
    if copy.contains("No Results") {
        faults.push("\"No Results\"; say \"No results\"".to_owned());
    }
    faults.extend(jargon(copy, &words));
    if says_terminal(&words) {
        faults.push("\"terminal\" for a pane; say \"pane\"".to_owned());
    }
    if has(&words, "machine") || has(&words, "machines") {
        faults.push("\"machine\"; say \"host\" (or \"this Mac\")".to_owned());
    }
    faults
}

const DEBUG: &str = "Rust Debug text; quote the value or say it in words";

/// Whether `copy` formats a value with `Debug`.
fn debug(copy: &str) -> bool {
    copy.contains(":?}") || copy.contains(":#?}")
}

/// [`faults`] for a literal handed to a named sink outside the views
/// (not `Some`, which also wraps identity keys). There no literal is an
/// element key, so one that is only holes (`"{outcome:?}"`) is still words
/// a person reads.
fn sink_faults(copy: &str) -> Vec<String> {
    if code(copy) && debug(copy) {
        return vec![DEBUG.to_owned()];
    }
    faults(copy)
}

/// Whether `words` (lower-cased [`prose`]) has `word` whole.
fn has(words: &str, word: &str) -> bool {
    words.split(|c: char| !is_word(c)).any(|w| w == word)
}

/// The [`JARGON`] in `words`, and a raw `snake_case` code in `copy` (an
/// environment variable's capitals are its name, not a code).
fn jargon(copy: &str, words: &str) -> Vec<String> {
    let mut faults: Vec<String> = (JARGON.iter())
        .filter(|word| has(words, word))
        .map(|word| format!("jargon \"{word}\"; say what happened plainly"))
        .collect();
    let cased = strip(copy, false);
    if let Some(code) = cased.split(|c: char| !is_word(c)).find(|w| snake(w)) {
        faults.push(format!("raw code \"{code}\"; say what it means"));
    }
    faults
}

/// Whether `words` calls a pane a terminal: "terminal" outside the
/// [`TERMINAL_NAMES`].
fn says_terminal(words: &str) -> bool {
    let mut named = words.to_owned();
    for name in TERMINAL_NAMES {
        named = named.replace(name, "");
    }
    has(&named, "terminal") || has(&named, "terminals")
}

/// `copy` lower-cased, without its format holes (`{name}`) and code spans
/// (`` `phux update` ``), which are not words.
fn prose(copy: &str) -> String {
    strip(copy, true)
}

fn strip(copy: &str, lower: bool) -> String {
    let mut out = String::with_capacity(copy.len());
    let (mut hole, mut code) = (false, false);
    for c in copy.chars() {
        match c {
            '{' if !code => hole = true,
            '}' if hole => hole = false,
            '`' if !hole => code = !code,
            _ if hole || code => {}
            c if lower => out.extend(c.to_lowercase()),
            c => out.push(c),
        }
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A `snake_case` code: lower-case words joined by underscores.
fn snake(word: &str) -> bool {
    let word = word.trim_matches('\'');
    word.contains('_')
        && !word.starts_with('_')
        && !word.ends_with('_')
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A string token's text, without its quotes (`"..."`, `r#"..."#`).
fn unquote(token: &str) -> Option<&str> {
    let token = token.strip_prefix('b').unwrap_or(token);
    let token = token.strip_prefix('r').unwrap_or(token);
    let token = token.trim_matches('#');
    token.strip_prefix('"')?.strip_suffix('"')
}

/// Where the value a person reads ends, for the sink at `at`: the call's
/// closing parenthesis, or a field's next top-level comma or brace.
fn sink_end(tokens: &[&str], at: usize) -> Option<usize> {
    let name = *tokens.get(at)?;
    let next = tokens.get(at + 1).copied();
    let call = CALLS.contains(&name) || (name == "new" && constructor(tokens, at));
    if call && next == Some("(") {
        return Some(group_end(tokens, at + 1));
    }
    if FIELDS.contains(&name) && next == Some(":") {
        let mut depth = 0_usize;
        for (end, token) in tokens.iter().enumerate().skip(at + 2) {
            match *token {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" | "," | ";" if depth == 0 => return Some(end),
                ")" | "]" | "}" => depth -= 1,
                _ => {}
            }
        }
    }
    // A command's title in the table: `row!(Shortcut::X, "Title", ..)`.
    if name == "row" && next == Some("!") {
        return Some(group_end(tokens, at + 2));
    }
    None
}

/// Whether the `new` at `at` is one of the [`NEW`] constructors.
fn constructor(tokens: &[&str], at: usize) -> bool {
    at >= 2 && tokens[at - 1] == "::" && NEW.contains(&tokens[at - 2])
}

/// `src/x.rs:12: "copy" -- why` for each fault in `text` at `rel`.
fn check(rel: &str, text: &str) -> Vec<String> {
    let all = tokens_and_strings(text);
    let tokens = without_attributes(&production(&all));
    let mut problems = Vec::new();
    let mut say = |token: &str, sink: bool| {
        let Some(copy) = unquote(token) else { return };
        let offset = token.as_ptr() as usize - text.as_ptr() as usize;
        let line = text[..offset].matches('\n').count() + 1;
        let found = if sink {
            sink_faults(copy)
        } else {
            faults(copy)
        };
        for fault in found {
            let shown: String = copy.chars().take(60).collect();
            problems.push(format!("{rel}:{line}: \"{shown}\" -- {fault}"));
        }
    };
    if VIEWS.iter().any(|view| rel.starts_with(view)) {
        for token in &tokens {
            say(token, false);
        }
        return problems;
    }
    let mut at = 0;
    while at < tokens.len() {
        let Some(end) = sink_end(&tokens, at) else {
            at += 1;
            continue;
        };
        let sink = &tokens[at..end.min(tokens.len())];
        let named = tokens[at] != "Some";
        for token in sink {
            say(token, named);
        }
        for name in sink.iter().filter(|token| local(token)) {
            for token in binding(&tokens, at, name).map_or(&[][..], |value| &tokens[value]) {
                say(token, named);
            }
        }
        at = end.max(at + 1);
    }
    problems
}

/// Whether `token` could name a local: a lower-case word.
fn local(token: &str) -> bool {
    token.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The value of the nearest `let name = ..;` (or `let mut name`) before
/// `at` in the same function: copy built ahead of the sink that says it.
fn binding(tokens: &[&str], at: usize, name: &str) -> Option<std::ops::Range<usize>> {
    for start in (0..at).rev() {
        match tokens[start] {
            "fn" => return None,
            "let" => {}
            _ => continue,
        }
        let named = start + 1 + usize::from(tokens.get(start + 1) == Some(&"mut"));
        if tokens.get(named) == Some(&name) && tokens.get(named + 1) == Some(&"=") {
            return Some(named + 2..statement_end(tokens, named + 2));
        }
    }
    None
}

/// The index of the `;` that ends the statement whose value starts at
/// `from`, or the end of `tokens`.
fn statement_end(tokens: &[&str], from: usize) -> usize {
    let mut depth = 0_usize;
    for (end, token) in tokens.iter().enumerate().skip(from) {
        match *token {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            ";" if depth == 0 => return end,
            _ => {}
        }
    }
    tokens.len()
}

/// `tokens` without attributes (`#[expect(.., reason = "..")]`): a reason
/// is for whoever reads the code.
fn without_attributes<'a>(tokens: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut at = 0;
    while let Some(&token) = tokens.get(at) {
        if token == "#" && tokens.get(at + 1) == Some(&"[") {
            at = group_end(tokens, at + 1);
        } else {
            out.push(token);
            at += 1;
        }
    }
    out
}

/// The folders and files of modules their parent declares only under
/// `#[cfg(test)]` (`#[cfg(test)] mod runtime;` in `src/desk/phone.rs` is
/// `src/desk/phone/runtime`), as path prefixes.
fn test_modules(files: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (rel, text) in files {
        let dir = rel.strip_suffix(".rs").unwrap_or(rel);
        let dir = dir
            .strip_suffix("/mod")
            .or_else(|| dir.strip_suffix("/lib"))
            .unwrap_or(dir);
        let mut lines = text.lines().map(str::trim);
        while let Some(line) = lines.next() {
            if line != "#[cfg(test)]" {
                continue;
            }
            let Some(name) = lines.next().and_then(|l| l.strip_prefix("mod ")) else {
                continue;
            };
            if let Some(name) = name.strip_suffix(';') {
                out.push(format!("{dir}/{name}"));
            }
        }
    }
    out
}

fn problems(root: &Path) -> Vec<String> {
    let mut rels = Vec::new();
    sources(root, &root.join("src"), &mut rels);
    rels.sort();
    let files: Vec<(String, String)> = (rels.into_iter())
        .map(|rel| {
            let text = super::read(&root.join(&rel));
            (rel, text)
        })
        .collect();
    let tests = test_modules(&files);
    let skipped = |rel: &str| {
        let in_test = |module: &String| {
            rel.strip_prefix(module.as_str())
                .is_some_and(|rest| rest == ".rs" || rest.starts_with('/'))
        };
        is_test(rel) || tests.iter().any(in_test) || EXEMPT.iter().any(|p| rel.starts_with(p))
    };
    let mut problems = Vec::new();
    for (rel, text) in &files {
        if !skipped(rel) {
            problems.extend(check(rel, text));
        }
    }
    problems.dedup();
    problems
}

#[test]
fn rune_speaks_plainly_and_in_phux_words() {
    let problems = problems(super::rune());
    assert!(
        problems.is_empty(),
        "{} piece(s) of copy break docs/cli-style.md:\n  {}",
        problems.len(),
        problems.join("\n  ")
    );
}

#[test]
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "the fixtures are the source text the policy reads"
)]
fn each_fault_is_found() {
    for (copy, why) in [
        ("Move {} did not settle: {outcome:?}", "Debug"),
        ("Move did not settle.", "settle"),
        ("Not queued: session_unavailable", "session_unavailable"),
        ("Close this tab and its {} terminals?", "pane"),
        ("This window shows another machine.", "host"),
        ("No Results", "No results"),
    ] {
        let found = faults(copy);
        assert!(found.iter().any(|f| f.contains(why)), "{copy}: {found:?}");
    }
}

#[test]
fn names_holes_and_code_spans_pass() {
    for copy in [
        "Find in Terminal",
        "Quick terminal shortcut",
        "Back to terminal",
        "Close {pane}? Anything running in it ends.",
        "Run `phux update` on {host_name}.",
        "Terminal font. One that isn't installed shows the system's.",
        "No results",
        "machine-{LOCAL}",
        "Paste the line below into Terminal.",
    ] {
        assert_eq!(faults(copy), Vec::<String>::new(), "{copy}");
    }
}

#[test]
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "the fixture is the source text the policy reads"
)]
fn only_what_a_person_reads_is_checked() {
    let text = "fn f(d: &mut Desk) {\n    d.say(NoticeKind::Error, format!(\"x {e:?}\"));\n    \
                eprintln!(\"{e:?}\");\n    d.key(\"machine-switch\");\n}\n\
                #[cfg(test)]\nmod tests {\n    fn g(d: &mut Desk) { d.say(Info, \"a terminal\"); }\n}\n";
    let found = check("src/x.rs", text);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("src/x.rs:2: "), "{found:?}");
}

#[test]
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "the fixture is the source text the policy reads"
)]
fn copy_built_ahead_of_its_sink_is_checked() {
    let text = "fn f(d: &mut Desk) {\n    let why = format!(\"no session {:?}\", s);\n    \
                d.say(NoticeKind::Error, why);\n    \
                d.abandon_layout(op, &format!(\"{outcome:?}\"));\n}\n\
                fn g(d: &mut Desk) {\n    d.say(NoticeKind::Info, why);\n    \
                let key = format!(\"{k:?}\");\n    d.key(key);\n}\n";
    let found = check("src/x.rs", text);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].starts_with("src/x.rs:2: "), "{found:?}");
    assert!(found[1].starts_with("src/x.rs:4: "), "{found:?}");
}
