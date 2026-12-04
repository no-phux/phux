//! Every animated transition honours Reduce Motion (`END_STATE.md`, Motion).
//!
//! The tokens' spring pairs land at once under Reduce Motion
//! (`MotionPairs::for_motion`), and `src/ui/motion.rs` gates the rest. That
//! holds only while no view builds a transition or a spring of its own, so
//! this finds the ones that do: a `Transition` constructor or literal, a
//! spring constant or constructor, Rune's own motion tokens, or a view
//! reading Reduce Motion itself, anywhere in `src/` outside the motion
//! owners and tests. `Transition::none()` and `Spring::NONE` are instant
//! already and pass. Any one fails, named by file and line.

use std::path::Path;

use super::style::{is_test, sources};

/// Where transitions and springs are built: the tokens, the shared motion
/// helpers and the phone's page motion.
const OWNERS: &[&str] = &[
    "src/ui/tokens.rs",
    "src/ui/tokens/",
    "src/ui/motion.rs",
    "src/ui/phone/motion.rs",
];

/// The bypasses in one line of code, by what they are.
fn bypasses(line: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for (type_name, instant) in [
        ("Transition", "none"),
        ("SpringPair", "NONE"),
        ("Spring", "NONE"),
    ] {
        let path = format!("{type_name}::");
        let mut rest = line;
        while let Some(at) = rest.find(&path) {
            let whole = at == 0 || !is_word(rest.as_bytes()[at - 1]);
            let after = &rest[at + path.len()..];
            let name: String = after
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if whole && !name.is_empty() && name != instant {
                found.push(type_name);
            }
            rest = after;
        }
    }
    if literal(line) {
        found.push("Transition literal");
    }
    if line.contains("tok::motion::") {
        found.push("Rune motion token");
    }
    if line.contains("is_reduced_motion(") {
        found.push("Reduce Motion read");
    }
    found
}

/// A `Transition { .. }` built in place, not a type naming a block.
fn literal(line: &str) -> bool {
    let Some(at) = line.find("Transition {") else {
        return false;
    };
    let before = &line[..at];
    let whole = before.as_bytes().last().is_none_or(|&b| !is_word(b));
    whole && !before.contains("->") && !before.contains("impl ") && !before.contains("struct ")
}

const fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn problems(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    sources(root, &root.join("src"), &mut files);
    files.sort();
    let mut problems = Vec::new();
    for rel in files {
        if is_test(&rel) || OWNERS.iter().any(|owner| rel.starts_with(owner)) {
            continue;
        }
        let text = super::read(&root.join(&rel));
        // A file's inline test module sits at its end.
        let code = text.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
        for (index, line) in code.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for kind in bypasses(line) {
                problems.push(format!("{rel}:{}: {kind} `{}`", index + 1, line.trim()));
            }
        }
    }
    problems
}

#[test]
fn every_motion_site_goes_through_the_motion_owners() {
    let problems = problems(super::rune());
    assert!(
        problems.is_empty(),
        "{} motion site(s) bypass Reduce Motion; build transitions in \
         src/ui/motion.rs (or src/ui/phone/motion.rs) from the tokens' springs:\n  {}",
        problems.len(),
        problems.join("\n  ")
    );
}

#[test]
fn each_bypass_counts_and_instant_motion_does_not() {
    for line in [
        ".transition(Transition::opacity())",
        ".transition(rune::Transition::move_edge(Edge::Top))",
        "Transition::asymmetric(a, b)",
        "let t = rune::Transition { insertion: e, ..Transition::identity() };",
        ".motion(rune::Spring::new(0.3, 0.0))",
        ".motion(Spring::SMOOTH)",
        "rune::SpringPair::new(a, b)",
        ".springs(rune::tok::motion::DEFAULT)",
        "d.still.set(cx.is_reduced_motion());",
    ] {
        assert!(!bypasses(line).is_empty(), "{line}");
    }
    for line in [
        ".transition(rune::Transition::none())",
        ".motion(rune::Spring::NONE)",
        ".springs(rune::SpringPair::NONE)",
        ".transition(crate::ui::motion::fade(t))",
        ".motion(t.motion.drawer.enter)",
        "fn face(&self) -> rune::Transition {",
        "pub(super) fn pop(t: &Tokens) -> Transition {",
        "fn springs(p: &Look) -> rune::SpringPair {",
    ] {
        assert!(bypasses(line).is_empty(), "{line}");
    }
}
