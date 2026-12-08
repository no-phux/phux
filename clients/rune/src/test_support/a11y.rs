//! A lint over a window's accessibility tree: what a screen reader would
//! stumble on, checked on every gallery surface (`ui::gallery_tests::a11y`).
//!
//! - Every control a reader can land on and press (a control's role, or a
//!   click action on any node) has a name: an unnamed button is read as
//!   "button", and nobody can tell which.
//! - A name is words, never a lone glyph or a `Debug` dump.
//! - Siblings' keys are unique: two keyed alike under one parent make a
//!   reader's actions and the desk's `focus_chrome` land on the wrong one.
//!   (A key is its parent's: every card has its own `rim`.)

use std::collections::HashMap;

use serde_json::Value;

/// Roles a reader presses or edits, which therefore need a name.
const CONTROLS: [&str; 13] = [
    "button",
    "check-box",
    "switch",
    "radio-button",
    "tab",
    "link",
    "menu-item",
    "tree-item",
    "combo-box",
    "slider",
    "text-input",
    "multiline-text-input",
    "list-box-option",
];

/// Every finding in `tree`, as `role key: what is wrong`.
pub(crate) fn lint(tree: &Value) -> Vec<String> {
    let mut found = Vec::new();
    walk(tree, &mut found);
    found
}

fn walk(node: &Value, found: &mut Vec<String>) {
    let role = node["role"].as_str().unwrap_or_default();
    let key = node["key"].as_str().unwrap_or_default();
    let disabled = node["states"].to_string().contains("disabled");
    if is_control(node) && !disabled {
        let name = node["name"].as_str().unwrap_or_default().trim();
        if !is_words(name) {
            found.push(format!("{role} {key}: named {name:?}"));
        }
    }
    let children = node["children"].as_array().map_or(&[][..], Vec::as_slice);
    let mut keys: HashMap<&str, usize> = HashMap::new();
    for child in children {
        if let Some(key) = child["key"].as_str() {
            *keys.entry(key).or_default() += 1;
        }
        walk(child, found);
    }
    let mut twice: Vec<_> = keys.into_iter().filter(|(_, n)| *n > 1).collect();
    twice.sort_unstable();
    found.extend(
        twice
            .into_iter()
            .map(|(k, n)| format!("{k}: keyed {n} times in {key}")),
    );
}

/// How many controls `tree` holds: a lint that met none checked nothing.
pub(crate) fn controls(tree: &Value) -> usize {
    let here = usize::from(is_control(tree));
    let children = tree["children"].as_array().map_or(&[][..], Vec::as_slice);
    here + children.iter().map(controls).sum::<usize>()
}

/// Whether a reader presses or edits `node`.
fn is_control(node: &Value) -> bool {
    let role = node["role"].as_str().unwrap_or_default();
    let clicks = (node["actions"].as_array().into_iter().flatten()).any(|a| a == "click");
    CONTROLS.contains(&role) || clicks
}

/// Whether `name` reads as words: a letter or digit in it, and no `Debug`
/// shape (`Some(`, `{ ... }`).
fn is_words(name: &str) -> bool {
    let spoken = name.chars().any(char::is_alphanumeric);
    let debug = ["Some(", "None", "\")", " { "]
        .iter()
        .any(|d| name.contains(d));
    spoken && !debug
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::lint;

    #[test]
    fn an_unnamed_control_and_a_repeated_key_are_found() {
        let tree = json!({"role": "window", "children": [
            {"role": "button", "key": "a", "name": "Close"},
            {"role": "button", "key": "b", "name": "×"},
            {"role": "button", "key": "a", "name": "Some(\"x\")"},
            {"role": "button", "key": "c", "states": ["disabled"]},
            {"role": "group", "key": "d", "children": [{"key": "rim"}]},
            {"role": "group", "key": "e", "children": [{"key": "rim"}]},
        ]});
        assert_eq!(
            lint(&tree),
            [
                "button b: named \"×\"",
                "button a: named \"Some(\\\"x\\\")\"",
                "a: keyed 2 times in "
            ]
        );
    }
}
