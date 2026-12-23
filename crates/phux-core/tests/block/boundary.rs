//! What the model's source may not say. Core knows blocks, not what a
//! creator makes of them.

use std::fs;
use std::path::{Path, PathBuf};

use phux_core::block::CreatorName;

/// Words only a creator needs, whole or as part of an identifier.
const CREATOR_WORDS: &[&str] = &[
    "terminal",
    "term",
    "pty",
    "osc",
    "scrollback",
    "pane",
    "shell",
    "job",
    "app",
    "document",
    "browser",
    "conversation",
    "ghostty",
    "libghostty",
    "claude",
    "codex",
    "phux",
];

/// Ways out of pure data, and ways into bytes core must not read.
const OUTSIDE_WORDS: &[&str] = &["fs", "env", "net", "thread", "instant"];

/// Whole identifiers, where one word would be too common.
const OUTSIDE_NAMES: &[&str] = &["from_slice", "SystemTime", "std::io", "std::process"];

/// Positions are exact, so only the serde shims name a float.
const FLOATS: &[&str] = &["f32", "f64"];
const SHIMS: &[&str] = &["open.rs", "stored.rs"];

/// A line without its comment.
fn code(line: &str) -> &str {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") {
        return "";
    }
    trimmed.split(" //").next().unwrap()
}

/// Lowercase words, splitting `snake_case` and `CamelCase`, plurals cut.
fn words(code: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut lower = false;
    for c in code.chars() {
        if !c.is_alphanumeric() || (c.is_uppercase() && lower) {
            words.push(String::new());
        }
        lower = c.is_lowercase() || c.is_ascii_digit();
        if c.is_alphanumeric() {
            words.last_mut().unwrap().extend(c.to_lowercase());
        }
    }
    for word in &mut words {
        if let Some(one) = word.strip_suffix('s').filter(|one| one.len() > 2) {
            *word = one.to_owned();
        }
    }
    words
}

/// Why core may not hold this line, if it may not.
fn fault(line: &str, shim: bool) -> Option<String> {
    // Counting per thread, in tests, is not starting one.
    let code = &code(line).replace("thread_local!", "");
    let creator = code
        .split('"')
        .skip(1)
        .step_by(2)
        .find(|text| CreatorName::new(*text).is_ok());
    if let Some(name) = creator {
        return Some(format!("names the creator {name}"));
    }
    if let Some(name) = OUTSIDE_NAMES.iter().find(|name| code.contains(**name)) {
        return Some(format!("says {name}"));
    }
    let word = words(code).into_iter().find(|word| {
        let word = word.as_str();
        CREATOR_WORDS.contains(&word)
            || OUTSIDE_WORDS.contains(&word)
            || (!shim && FLOATS.contains(&word))
    })?;
    Some(format!("says {word}"))
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn the_model_names_no_creator_and_does_no_io() {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let mut files = Vec::new();
    sources(&Path::new(&root).join("src/block"), &mut files);
    assert!(files.len() > 10, "found {files:?}");
    let mut faults = Vec::new();
    for file in files {
        // Compiled only for its own tests, where it has to play a creator.
        if file.ends_with("ops/cost.rs") || file.ends_with("narrow_tests.rs") {
            continue;
        }
        let shim = SHIMS.iter().any(|name| file.ends_with(name));
        for (line, text) in (1..).zip(fs::read_to_string(&file).unwrap().lines()) {
            if let Some(fault) = fault(text, shim) {
                faults.push(format!("{}:{line} {fault}", file.display()));
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn the_check_above_would_notice() {
    for bad in [
        "Terminal,",
        "Pty(u32),",
        "fn is_terminal(&self) -> bool {",
        "kind::TerminalLaunch",
        "scrollback_bytes: u32,",
        r#"if made_by.creator.as_str() == "phux.job" {"#,
        r#"matches!(name, "acme.board")"#,
        r#"name.starts_with("phux.")"#,
        r#"flavor.as_str() == "shell""#,
        "let panes = 1; // blocks",
        "serde_json::from_slice(&options.bytes)",
        "std::fs::read(path)",
        "SystemTime::now()",
        "share: f32,",
    ] {
        assert!(fault(bad, false).is_some(), "{bad}");
    }
    for good in [
        "/// `phux.terminal` makes one.",
        "let a = 1; // a terminal",
        r#"#[error("is in more than one spot, first in tab {0}")]"#,
        "OutsideKind::Agent",
    ] {
        assert_eq!(fault(good, false), None, "{good}");
    }
}
