//! Every Rune pin agrees, in the manifest and the lockfile.
//!
//! Git dependencies don't inherit Rune's workspace patches, so the client
//! repeats them under `[patch.crates-io]`; a bump that misses one links two
//! Rune revisions. The upstream follower bumps by editing these entries and
//! running `cargo update -p rune`; these tests keep that honest.

use std::collections::{BTreeMap, BTreeSet};

use toml::{Table, Value};

const UPSTREAM: &str = "https://github.com/anomalyco/rune";

/// Direct Rune crates.
const DIRECT: &[&str] = &["rune", "rune-notify", "rune-perf", "rune-kit"];
/// The crates.io patches Rune's own workspace applies.
const PATCHES: &[&str] = &[
    "winit",
    "sctk-adwaita",
    "parley_engine",
    "wgpu-hal",
    "accesskit_windows",
    "accesskit_macos",
];
/// Retired: Rune folded it into `rune`. Reintroducing it links a second copy.
const REMOVED: &[&str] = &["rune-mac"];

/// Hold: upstream #1550 (a7eefe09a6cb, the commit after this one) scopes
/// modals strictly, which makes the phone's sibling keyboard/accessory inert
/// and changes nested focus-return lifetimes. Moving past it needs an
/// ownership adaptation that keeps modal lifetimes, background scroll/focus
/// identity and the keyboard/accessory layout while input stays out of the
/// terminals; exempting siblings, dispatching around inert controls, or a
/// fake popover is not one. Delete this hold in the PR that lands that
/// adaptation.
const HELD_AT: &str = "d16ece223d6b86c4ab5ee4e95819ed9e511c181d";

/// Every `name = { git = ... }` entry, at any depth (target tables too).
fn git_entries<'a>(table: &'a Table, found: &mut BTreeMap<&'a str, Vec<&'a Table>>) {
    for (name, value) in table {
        let Some(spec) = value.as_table() else {
            continue;
        };
        if spec.contains_key("git") {
            found.entry(name.as_str()).or_default().push(spec);
        } else {
            git_entries(spec, found);
        }
    }
}

fn manifest() -> Table {
    super::toml(&super::rune().join("Cargo.toml"))
}

/// The manifest's entries that pin upstream Rune.
fn rune_entries(manifest: &Table) -> BTreeMap<&str, Vec<&Table>> {
    let mut all = BTreeMap::new();
    git_entries(manifest, &mut all);
    all.retain(|_, specs| {
        specs
            .iter()
            .any(|spec| spec.get("git").and_then(Value::as_str) == Some(UPSTREAM))
    });
    all
}

/// Every `rev` the manifest pins Rune at (`None` for an entry without one).
fn manifest_revs(manifest: &Table) -> BTreeSet<Option<String>> {
    rune_entries(manifest)
        .values()
        .flatten()
        .map(|spec| spec.get("rev").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

/// The lockfile's `[[package]]` tables.
fn packages() -> Vec<Table> {
    let mut lock = super::toml(&super::rune().join("Cargo.lock"));
    let Some(Value::Array(packages)) = lock.remove("package") else {
        panic!("Cargo.lock has no [[package]]");
    };
    packages
        .into_iter()
        .filter_map(|package| match package {
            Value::Table(table) => Some(table),
            _ => None,
        })
        .collect()
}

fn field<'a>(table: &'a Table, key: &str) -> &'a str {
    table.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn names(list: &[&'static str]) -> BTreeSet<&'static str> {
    list.iter().copied().collect()
}

#[test]
fn manifest_pins_exactly_the_expected_crates() {
    let manifest = manifest();
    let pinned: BTreeSet<&str> = rune_entries(&manifest).into_keys().collect();
    assert_eq!(
        pinned,
        &names(DIRECT) | &names(PATCHES),
        "the crates pinned to {UPSTREAM}"
    );
    let patched: BTreeSet<&str> = manifest
        .get("patch")
        .and_then(|patch| patch.get("crates-io"))
        .and_then(Value::as_table)
        .map(|table| table.keys().map(String::as_str).collect())
        .unwrap_or_default();
    let missing: Vec<_> = names(PATCHES).difference(&patched).copied().collect();
    assert!(
        missing.is_empty(),
        "every Rune workspace patch must be repeated under [patch.crates-io]; missing {missing:?}"
    );
}

#[test]
fn removed_pins_never_return() {
    let manifest = manifest();
    let mut all = BTreeMap::new();
    git_entries(&manifest, &mut all);
    let packages = packages();
    for removed in REMOVED {
        assert!(
            !all.contains_key(removed),
            "{removed} is retired; it links a second Rune"
        );
        assert!(
            packages
                .iter()
                .all(|package| field(package, "name") != *removed),
            "{removed} is retired but still in Cargo.lock"
        );
    }
}

#[test]
fn every_manifest_pin_is_one_immutable_rev() {
    let manifest = manifest();
    let revs = manifest_revs(&manifest);
    assert_eq!(revs.len(), 1, "Rune pins disagree: {revs:?}");
    let rev = revs.into_iter().next().flatten().unwrap_or_default();
    assert!(
        rev.len() == 40
            && rev
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "pin a full commit, not a branch or tag: {rev:?}"
    );
    for (name, specs) in rune_entries(&manifest) {
        for spec in specs {
            assert!(
                !spec.contains_key("branch") && !spec.contains_key("tag"),
                "{name} names a branch or tag: {spec}"
            );
        }
    }
}

#[test]
fn lockfile_resolves_every_rune_crate_to_the_pin() {
    let prefix = format!("git+{UPSTREAM}");
    let sources: BTreeSet<String> = packages()
        .iter()
        .map(|package| field(package, "source"))
        .filter(|source| source.starts_with(&prefix))
        .map(str::to_owned)
        .collect();
    let wanted: BTreeSet<String> = manifest_revs(&manifest())
        .into_iter()
        .map(|rev| {
            let rev = rev.unwrap_or_default();
            format!("{prefix}?rev={rev}#{rev}")
        })
        .collect();
    assert_eq!(
        sources, wanted,
        "run `cargo update --manifest-path clients/rune/Cargo.toml -p rune`"
    );
}

#[test]
fn pin_is_held_before_strict_modal_scope() {
    assert_eq!(
        manifest_revs(&manifest()),
        BTreeSet::from([Some(HELD_AT.to_owned())]),
        "Rune is held before upstream #1550's strict modal scope; see HELD_AT in \
         clients/rune/tests/policy/pins.rs for what an adaptation must keep."
    );
}
