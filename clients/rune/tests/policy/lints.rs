//! Rune's lint policy is the root workspace's, plus a short, reasoned list.

use toml::{Table, Value};

/// Rune's departures from the root `[workspace.lints]`: group, lint, level.
/// Each one carries a comment in clients/rune/Cargo.toml saying why.
const EXCEPTIONS: &[(&str, &str, &str)] = &[
    ("rust", "unsafe_code", "deny"),
    ("rust", "linker_messages", "allow"),
    ("clippy", "suboptimal_flops", "allow"),
    ("clippy", "cast_precision_loss", "allow"),
    ("clippy", "many_single_char_names", "allow"),
];

fn exception(group: &str, lint: &str) -> Option<&'static str> {
    EXCEPTIONS
        .iter()
        .find(|(g, l, _)| *g == group && *l == lint)
        .map(|(_, _, level)| *level)
}

fn root_lints() -> Table {
    let mut manifest = super::toml(&super::repo().join("Cargo.toml"));
    let Some(Value::Table(mut workspace)) = manifest.remove("workspace") else {
        panic!("the root Cargo.toml has no [workspace]");
    };
    let Some(Value::Table(lints)) = workspace.remove("lints") else {
        panic!("the root Cargo.toml has no [workspace.lints]");
    };
    lints
}

fn rune_lints() -> Table {
    let mut manifest = super::toml(&super::rune().join("Cargo.toml"));
    let Some(Value::Table(lints)) = manifest.remove("lints") else {
        panic!("clients/rune/Cargo.toml has no [lints]");
    };
    lints
}

fn level<'a>(lints: &'a Table, group: &str, lint: &str) -> Option<&'a Value> {
    lints.get(group)?.as_table()?.get(lint)
}

/// Every `(group, lint, level)` in a `[lints]` table.
fn entries(lints: &Table) -> Vec<(&str, &str, &Value)> {
    lints
        .iter()
        .filter_map(|(group, table)| Some((group, table.as_table()?)))
        .flat_map(|(group, table)| {
            table
                .iter()
                .map(move |(lint, level)| (group.as_str(), lint.as_str(), level))
        })
        .collect()
}

/// Whether the line above `key = ...` in `text` is a `#` comment.
fn commented(text: &str, key: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    lines
        .windows(2)
        .find(|pair| pair[1].split('=').next().map(str::trim) == Some(key))
        .is_some_and(|pair| pair[0].trim().starts_with('#'))
}

fn assert_none(problems: &[String]) {
    assert!(
        problems.is_empty(),
        "clients/rune/Cargo.toml [lints] departs from the root [workspace.lints]:\n  {}\n\
         Match the root, or list the departure in EXCEPTIONS (tests/policy/lints.rs) \
         with a `#` reason comment above it in clients/rune/Cargo.toml.",
        problems.join("\n  ")
    );
}

#[test]
fn every_root_lint_has_the_same_level_in_rune() {
    let (root, rune) = (root_lints(), rune_lints());
    let problems: Vec<String> = entries(&root)
        .into_iter()
        .filter(|(group, lint, _)| exception(group, lint).is_none())
        .filter(|(group, lint, wanted)| level(&rune, group, lint) != Some(*wanted))
        .map(|(group, lint, wanted)| {
            let got =
                level(&rune, group, lint).map_or_else(|| "nothing".to_owned(), ToString::to_string);
            format!("{group}.{lint}: root says {wanted}, Rune says {got}")
        })
        .collect();
    assert_none(&problems);
}

#[test]
fn rune_adds_nothing_outside_the_exception_list() {
    let (root, rune) = (root_lints(), rune_lints());
    let problems: Vec<String> = entries(&rune)
        .into_iter()
        .filter(|(group, lint, _)| {
            level(&root, group, lint).is_none() && exception(group, lint).is_none()
        })
        .map(|(group, lint, _)| {
            format!("{group}.{lint} is neither a root lint nor a listed exception")
        })
        .collect();
    assert_none(&problems);
}

#[test]
fn each_exception_is_set_and_explained() {
    let (root, rune) = (root_lints(), rune_lints());
    let text = super::read(&super::rune().join("Cargo.toml"));
    let mut problems = Vec::new();
    for &(group, lint, wanted) in EXCEPTIONS {
        if level(&rune, group, lint).and_then(Value::as_str) != Some(wanted) {
            problems.push(format!(
                "{group}.{lint}: the exception says {wanted:?}, Rune does not"
            ));
        }
        if level(&root, group, lint).and_then(Value::as_str) == Some(wanted) {
            problems.push(format!(
                "{group}.{lint}: the root already says {wanted:?}; not an exception"
            ));
        }
        if !commented(&text, lint) {
            problems.push(format!(
                "{group}.{lint}: needs a `#` reason comment on the line above it"
            ));
        }
    }
    assert_none(&problems);
}

/// The xtask crate (clients/rune/xtask) holds the same bar as Rune.
#[test]
fn xtask_lints_are_runes() {
    let mut manifest = super::toml(&super::rune().join("xtask/Cargo.toml"));
    let Some(Value::Table(xtask)) = manifest.remove("lints") else {
        panic!("clients/rune/xtask/Cargo.toml has no [lints]");
    };
    assert_eq!(
        xtask,
        rune_lints(),
        "clients/rune/xtask/Cargo.toml [lints] must equal clients/rune/Cargo.toml [lints]"
    );
}

fn walk_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
    {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            walk_rs(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Ratchet: no new `#[allow(...)]` or `#[ignore...]` attributes in `clients/rune/src/`.
/// Enforces the upstream-adaptation rule previously stated only in `.opencode/agents/rune-upstream.md`.
/// Equal-only so removals must lower the ceiling.
const SRC_ALLOW_CEILING: usize = 36;
const SRC_IGNORE_CEILING: usize = 3;

#[test]
fn no_new_allows_or_ignored_tests_in_rune_src() {
    let mut files = Vec::new();
    walk_rs(&super::rune().join("src"), &mut files);
    let mut allows = 0usize;
    let mut ignores = 0usize;
    for path in files {
        for line in super::read(&path).lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("#[allow(") || trimmed.starts_with("#![allow(") {
                allows += 1;
            }
            if trimmed.starts_with("#[ignore") {
                ignores += 1;
            }
        }
    }
    assert_eq!(
        allows, SRC_ALLOW_CEILING,
        "clients/rune/src/ has {allows} #[allow] attributes (ceiling {SRC_ALLOW_CEILING}); \
         fix the cause rather than adding #[allow], or lower SRC_ALLOW_CEILING when removing one"
    );
    assert_eq!(
        ignores, SRC_IGNORE_CEILING,
        "clients/rune/src/ has {ignores} #[ignore] tests (ceiling {SRC_IGNORE_CEILING}); \
         do not skip tests, or lower SRC_IGNORE_CEILING when un-ignoring one"
    );
}
