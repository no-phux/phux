//! The shape ratchets (DEVELOP.md "Shape"): Rune grows by features composed
//! beside a small shared core, not by more state on the window.
//!
//! Three hold today's shape and only tighten: `Desk` and `Connection` gain
//! no field, a feature under `src/features/` imports no sibling feature,
//! and shared code names the phone modules no more often than it does now.

mod rust;

use rust::{fields, production, tokens};

/// Fields of `Desk` (src/desk.rs), `cfg`-gated ones included.
const DESK_FIELDS: usize = 63;

/// Fields of `Connection` (src/desk/connection.rs), `cfg`-gated ones included.
const CONNECTION_FIELDS: usize = 66;

/// Times production code outside the phone modules names one of them in a
/// path (`phone::Page`, `super::phone`, `use .. phone`).
///
/// One number, not a count per file: moving a call between two shared files
/// is not a new leak, and a table of the thirty-odd files that name one would
/// make every such move, rename and split edit the table. A leak has to move
/// the total, and the total is what this holds.
///
/// A `phone` field or argument (`desk.phone`, `list(phone: bool)`) is not a module
/// reference: the phone state is a field, held by `DESK_FIELDS`, and words in
/// comments and tests are not coupling. Counting every `phone` word instead
/// would read about a thousand mostly harmless sites.
const PHONE_REFERENCES: usize = 89;

/// `Err` with the remedy when `found` is not `ceiling`: above it the change
/// is refused, below it the constant has to follow so the gain is kept.
fn ratchet(
    what: &str,
    found: usize,
    ceiling: usize,
    constant: &str,
    remedy: &str,
) -> Result<(), String> {
    match found.cmp(&ceiling) {
        std::cmp::Ordering::Equal => Ok(()),
        std::cmp::Ordering::Greater => Err(format!(
            "{what}: {found}, over the ceiling of {ceiling}. {remedy} \
             The ceiling only moves down (clients/rune/DEVELOP.md, \"Shape\")."
        )),
        std::cmp::Ordering::Less => Err(format!(
            "{what}: {found}, under the ceiling of {ceiling}. Keep the gain: lower \
             `{constant}` in clients/rune/tests/policy/shape.rs to {found}."
        )),
    }
}

const STATE_REMEDY: &str = "New feature state belongs to its feature: a module under \
    `src/features/<name>/` that owns its state, reached through one field it already has \
    or passed to the calls that need it, not another field here.";

fn field_ratchet(source: &str, name: &str, ceiling: usize, constant: &str) -> Result<(), String> {
    let found = fields(&tokens(source), name)
        .ok_or_else(|| format!("no braced `struct {name}` this test can read; fix shape/rust.rs"))?
        .len();
    ratchet(
        &format!("`{name}` fields"),
        found,
        ceiling,
        constant,
        STATE_REMEDY,
    )
}

fn is_phone_name(name: &str) -> bool {
    name == "phone" || name.starts_with("phone_")
}

/// Whether `rel` is a phone module's file: `phone.rs`, `phone_toast.rs`, or
/// anything under a `phone/` directory.
fn is_phone(rel: &str) -> bool {
    rel.split('/')
        .any(|part| is_phone_name(part.strip_suffix(".rs").unwrap_or(part)))
}

/// The phone modules' names: the path component that makes each file one.
fn phone_modules(files: &[String]) -> Vec<&str> {
    let mut names: Vec<&str> = files
        .iter()
        .flat_map(|rel| rel.split('/'))
        .map(|part| part.strip_suffix(".rs").unwrap_or(part))
        .filter(|part| is_phone_name(part))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// Times `source`'s production code names one of `modules` in a path or a
/// `use`. Declaring the module (`mod phone;`) and a field or method of the
/// same name are not references to it.
fn phone_references(source: &str, modules: &[&str]) -> usize {
    let tokens = production(&tokens(source));
    let mut importing = false;
    let mut found = 0;
    for (at, token) in tokens.iter().enumerate() {
        match *token {
            "use" => importing = true,
            ";" => importing = false,
            _ => {}
        }
        let before = at.checked_sub(1).and_then(|before| tokens.get(before));
        let in_path = before == Some(&"::") || tokens.get(at + 1) == Some(&"::");
        if modules.contains(token) && (in_path || importing) {
            found += 1;
        }
    }
    found
}

/// `rel`'s feature and how many modules deep it sits below `features`:
/// `src/features/changes/view.rs` is `("changes", 2)`.
fn feature(rel: &str) -> Option<(&str, usize)> {
    let path = rel.strip_prefix("src/features/")?.strip_suffix(".rs")?;
    let path = path.strip_suffix("/mod").unwrap_or(path);
    Some((path.split('/').next()?, path.split('/').count()))
}

/// What a path names after the `::` before `at`: one name, or each entry of
/// a `{..}` group (`*` for a glob).
fn named<'a>(tokens: &[&'a str], at: usize) -> Vec<&'a str> {
    if tokens.get(at) != Some(&"{") {
        return tokens.get(at).copied().into_iter().collect();
    }
    let mut depth = 0_usize;
    let mut entry = false;
    let mut names = Vec::new();
    for token in tokens
        .get(at..rust::group_end(tokens, at))
        .unwrap_or_default()
    {
        match *token {
            "{" => (depth, entry) = (depth + 1, depth == 0),
            "}" => depth = depth.saturating_sub(1),
            "," => entry = depth == 1,
            name if entry => {
                names.push(name);
                entry = false;
            }
            _ => {}
        }
    }
    names
}

/// The sibling features `source` imports, as a file `depth` modules below
/// `features` in the feature `own`. Both spellings count: `features::other`
/// from anywhere, and a `super::` chain that climbs to `features`. A glob of
/// `features` counts as every sibling.
fn sibling_imports(source: &str, own: &str, depth: usize, features: &[&str]) -> Vec<String> {
    let tokens = tokens(source);
    let mut found = Vec::new();
    let mut climbed = 0_usize;
    for (at, pair) in tokens.windows(2).enumerate() {
        let reaches_features = match pair {
            ["super", "::"] => {
                climbed += 1;
                // Exactly `depth` climbs is `features`; more is above it.
                climbed == depth && tokens.get(at + 2) != Some(&"super")
            }
            ["features", "::"] => true,
            ["::", _] => false,
            _ => {
                climbed = 0;
                false
            }
        };
        if !reaches_features {
            continue;
        }
        for name in named(&tokens, at + 2) {
            if name == "*" || (name != own && features.contains(&name)) {
                found.push(name.to_owned());
            }
        }
    }
    found
}

/// Every `.rs` file under the client's `src/`, as `src/..`, sorted.
fn sources() -> Vec<String> {
    let mut files = Vec::new();
    super::style::sources(super::rune(), &super::rune().join("src"), &mut files);
    files.sort();
    files
}

fn source(rel: &str) -> String {
    super::read(&super::rune().join(rel))
}

fn assert_held(verdict: Result<(), String>) {
    if let Err(problem) = verdict {
        panic!("{problem}");
    }
}

#[test]
fn desk_and_connection_gain_no_field() {
    assert_held(field_ratchet(
        &source("src/desk.rs"),
        "Desk",
        DESK_FIELDS,
        "DESK_FIELDS",
    ));
    assert_held(field_ratchet(
        &source("src/desk/connection.rs"),
        "Connection",
        CONNECTION_FIELDS,
        "CONNECTION_FIELDS",
    ));
}

#[test]
fn a_new_field_is_refused_and_a_removed_one_lowers_the_ceiling() {
    let desk = "pub struct Desk { pub a: u8, #[cfg(unix)] b: Vec<(u8, u8)>, c: u8 }";
    assert_eq!(field_ratchet(desk, "Desk", 3, "DESK_FIELDS"), Ok(()));
    let over = field_ratchet(desk, "Desk", 2, "DESK_FIELDS").expect_err("one field too many");
    assert!(
        over.contains("`Desk` fields: 3, over the ceiling of 2"),
        "{over}"
    );
    assert!(over.contains("src/features/<name>/"), "{over}");
    let under = field_ratchet(desk, "Desk", 4, "DESK_FIELDS").expect_err("a field was removed");
    assert!(under.contains("lower `DESK_FIELDS`"), "{under}");
    assert!(under.contains("to 3"), "{under}");
    let unread = field_ratchet("struct Desk(u8);", "Desk", 1, "DESK_FIELDS");
    assert!(
        unread
            .expect_err("not braced")
            .contains("fix shape/rust.rs")
    );
}

#[test]
fn shared_code_names_the_phone_modules_no_more_than_it_does() {
    let files = sources();
    let modules = phone_modules(&files);
    assert!(modules.contains(&"phone"), "no phone module under src/");
    let found: usize = files
        .iter()
        .filter(|rel| !is_phone(rel) && !super::style::is_test(rel))
        .map(|rel| phone_references(&source(rel), &modules))
        .sum();
    assert_held(ratchet(
        "references to the phone modules from shared code",
        found,
        PHONE_REFERENCES,
        "PHONE_REFERENCES",
        "Phone-only behaviour belongs in a phone module (`src/desk/phone/`, `src/ui/phone/`): \
         give shared code one call into it instead of naming its types at each site.",
    ));
}

#[test]
fn a_phone_reference_counts_once_per_path() {
    let modules = ["phone", "phone_toast"];
    let count = |source: &str| phone_references(source, &modules);
    for (source, wanted) in [
        ("let page = phone::navigation::Page::Sessions;", 1),
        ("use super::phone;", 1),
        ("use crate::desk::{link, phone};", 1),
        ("pub phone: Option<phone::Phone>,", 1),
        (
            "fn f() { super::phone_toast::show(crate::ui::phone::ty()); }",
            2,
        ),
        // The declaration, a field, a method, and anything in a comment,
        // a string or a test.
        ("mod phone;", 0),
        ("if self.phone.is_some() { desk.phone(); }", 0),
        ("// phone::Page\nlet s = \"phone::Page\";", 0),
        ("#[cfg(test)]\nmod tests { use super::phone::Page; }", 0),
        ("let phones = phone_edge_color();", 0),
    ] {
        assert_eq!(count(source), wanted, "{source}");
    }
}

#[test]
fn phone_files_are_told_from_shared_ones() {
    for rel in [
        "src/desk/phone.rs",
        "src/desk/phone/navigation.rs",
        "src/ui/overlay/phone_toast.rs",
    ] {
        assert!(is_phone(rel), "{rel}");
    }
    assert!(!is_phone("src/ui/sidebar.rs"));
    assert!(!is_phone("src/desk/telephone.rs"));
    let files = ["src/ui/phone/a.rs", "src/ui/overlay/phone_toast.rs"].map(str::to_owned);
    assert_eq!(phone_modules(&files), ["phone", "phone_toast"]);
}

#[test]
fn a_feature_imports_no_sibling_feature() {
    let files = sources();
    let located: Vec<(&str, &str, usize)> = files
        .iter()
        .filter_map(|rel| feature(rel).map(|(own, depth)| (rel.as_str(), own, depth)))
        .collect();
    let mut features: Vec<&str> = located.iter().map(|(_, own, _)| *own).collect();
    features.dedup();
    assert!(!features.is_empty(), "no feature under src/features/");
    let problems: Vec<String> = located
        .iter()
        .flat_map(|(rel, own, depth)| {
            sibling_imports(&source(rel), own, *depth, &features)
                .into_iter()
                .map(move |other| format!("{rel}: the `{own}` feature imports `features::{other}`"))
        })
        .collect();
    assert!(
        problems.is_empty(),
        "a feature imports no sibling feature (clients/rune/DEVELOP.md, \"Shape\"):\n  {}\n\
         Move what both need into a shared module outside `src/features/` that each imports, \
         or compose the two in the caller that owns both.",
        problems.join("\n  ")
    );
}

#[test]
fn each_spelling_of_a_sibling_import_is_found() {
    let features = ["changes", "inbox", "search"];
    let found = |source: &str, depth: usize| sibling_imports(source, "changes", depth, &features);
    for (source, depth, wanted) in [
        ("use crate::features::inbox::Row;", 2, vec!["inbox"]),
        (
            "let row = crate::features::search::find();",
            1,
            vec!["search"],
        ),
        (
            "use crate::features::{changes::View, inbox, search::{a, b}};",
            2,
            vec!["inbox", "search"],
        ),
        ("use crate::features::*;", 2, vec!["*"]),
        ("use super::inbox::Row;", 1, vec!["inbox"]),
        ("use super::super::{inbox, view};", 2, vec!["inbox"]),
        // Its own modules, the shared core, and names that only look alike.
        ("use crate::features::changes::view::View;", 3, vec![]),
        ("use super::inbox;", 2, vec![]),
        ("use super::super::changes::view;", 2, vec![]),
        ("use super::super::super::inbox;", 2, vec![]),
        ("use crate::{desk::inbox, ui::search};", 1, vec![]),
        (
            "// crate::features::inbox\nlet s = \"features::inbox\";",
            1,
            vec![],
        ),
    ] {
        assert_eq!(found(source, depth), wanted, "{source}");
    }
}

#[test]
fn a_file_is_placed_in_its_feature() {
    assert_eq!(feature("src/features/changes/mod.rs"), Some(("changes", 1)));
    assert_eq!(
        feature("src/features/changes/view.rs"),
        Some(("changes", 2))
    );
    assert_eq!(
        feature("src/features/changes/view/tests.rs"),
        Some(("changes", 3))
    );
    assert_eq!(feature("src/features/inbox.rs"), Some(("inbox", 1)));
    assert_eq!(feature("src/features.rs"), None);
    assert_eq!(feature("src/desk/phone.rs"), None);
}
