//! Every Rune pin agrees, in the manifest and the lockfile.
//!
//! Git dependencies don't inherit Rune's workspace patches, so the client
//! repeats them under `[patch.crates-io]`; a bump that misses one links two
//! Rune revisions. The upstream follower bumps by editing these entries and
//! running `cargo update -p rune`; these tests keep that honest.

use std::collections::{BTreeMap, BTreeSet};

use toml::{Table, Value};

const UPSTREAM: &str = "https://github.com/anomalyco/rune";

/// Direct Rune crates (`rune-knobs` for the optional `opencode-view`,
/// `rune-psychoscript` for the optional `plugin-ui`).
const DIRECT: &[&str] = &[
    "rune",
    "rune-notify",
    "rune-perf",
    "rune-kit",
    "rune-knobs",
    "rune-motion",
    "rune-psychoscript",
];

/// psychoscript (MIT), `rune-psychoscript`'s JavaScript engine under the
/// optional `plugin-ui` feature. Our manifest never names it: Rune's
/// workspace pins it, and that pin is the one commit the lockfile may hold.
const PSYCHOSCRIPT: &str = "https://github.com/anomalyco/psychoscript";

/// opencode-rune (MIT), whose `session-view` draws an OpenCode timeline
/// under the optional `opencode-view` feature. Its crates come from one
/// commit, and that commit's own Rune pin must be ours: a git dependency
/// brings its Rune with it, and two revisions would link two Runes.
const OPENCODE_RUNE: &str = "https://github.com/anomalyco/opencode-rune";
/// The opencode-rune crates the manifest names.
const OPENCODE_DIRECT: &[&str] = &["session-view", "opencode-kit"];
/// The crates.io patches Rune's own workspace applies.
const PATCHES: &[&str] = &[
    "winit",
    "sctk-adwaita",
    "parley_engine",
    "wgpu-hal",
    "naga",
    "accesskit_windows",
    "accesskit_macos",
    "accesskit_atspi_common",
    "accesskit_unix",
];
/// Retired: Rune folded it into `rune`. Reintroducing it links a second copy.
const REMOVED: &[&str] = &["rune-mac"];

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
        .map_or_default(|table| table.keys().map(String::as_str).collect());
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

/// The manifest's entries that pin `url`.
fn entries_of<'a>(manifest: &'a Table, url: &str) -> BTreeMap<&'a str, Vec<&'a Table>> {
    let mut all = BTreeMap::new();
    git_entries(manifest, &mut all);
    all.retain(|_, specs| {
        specs
            .iter()
            .any(|spec| spec.get("git").and_then(Value::as_str) == Some(url))
    });
    all
}

/// The one `rev` every entry pinning `url` names.
fn one_rev(manifest: &Table, url: &str) -> String {
    let revs: BTreeSet<Option<&str>> = entries_of(manifest, url)
        .values()
        .flatten()
        .map(|spec| spec.get("rev").and_then(Value::as_str))
        .collect();
    assert_eq!(revs.len(), 1, "{url} pins disagree: {revs:?}");
    revs.into_iter()
        .next()
        .flatten()
        .unwrap_or_default()
        .to_owned()
}

/// The commit a lockfile `source` (`git+URL?rev=R#R`) or a dependency's
/// spelled-out source (`name version (git+URL?rev=R#R)`) pins `url` at.
fn locked_rev<'a>(source: &'a str, url: &str) -> Option<&'a str> {
    let start = source.find(&format!("git+{url}?rev="))?;
    let rest = &source[start + "git+?rev=".len() + url.len()..];
    let end = rest.find(['#', ')']).unwrap_or(rest.len());
    Some(&rest[..end])
}

/// The root manifest of Cargo's checkout of `repo` (`rune`,
/// `opencode-rune`) at `commit`, when a build fetched one.
fn checked_out_manifest(repo: &str, commit: &str) -> Option<Table> {
    let home = std::env::var_os("CARGO_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cargo")))?;
    let checkouts = std::fs::read_dir(home.join("git/checkouts")).ok()?;
    let prefix = format!("{repo}-");
    let manifest = checkouts
        .filter_map(Result::ok)
        .filter(|dir| {
            // `rune-<hash>`, not another repository whose name starts so.
            let name = dir.file_name().to_string_lossy().into_owned();
            name.strip_prefix(&prefix)
                .is_some_and(|hash| hash.bytes().all(|b| b.is_ascii_hexdigit()))
        })
        .flat_map(|dir| std::fs::read_dir(dir.path()).into_iter().flatten())
        .filter_map(Result::ok)
        .find(|rev| commit.starts_with(&*rev.file_name().to_string_lossy()))?
        .path()
        .join("Cargo.toml");
    manifest.is_file().then(|| super::toml(&manifest))
}

/// The `rev` a workspace manifest's `[workspace.dependencies]` names for `name`.
fn workspace_rev(manifest: &Table, name: &str) -> Option<String> {
    manifest
        .get("workspace")?
        .get("dependencies")?
        .get(name)?
        .get("rev")?
        .as_str()
        .map(str::to_owned)
}

/// The Rune revision opencode-rune's own root manifest pins at `commit`,
/// read from Cargo's checkout of it when one exists (a build fetched it).
fn checked_out_rune_rev(commit: &str) -> Option<String> {
    workspace_rev(&checked_out_manifest("opencode-rune", commit)?, "rune")
}

#[test]
fn opencode_rune_is_one_optional_commit() {
    let manifest = manifest();
    let entries = entries_of(&manifest, OPENCODE_RUNE);
    let named: BTreeSet<&str> = entries.keys().copied().collect();
    assert_eq!(
        named,
        names(OPENCODE_DIRECT),
        "the crates pinned to {OPENCODE_RUNE}"
    );
    for (name, specs) in &entries {
        for spec in specs {
            assert!(
                !spec.contains_key("branch") && !spec.contains_key("tag"),
                "{name} names a branch or tag: {spec}"
            );
            assert_eq!(
                spec.get("optional").and_then(Value::as_bool),
                Some(true),
                "{name} is only for the opencode-view feature"
            );
        }
    }
    let rev = one_rev(&manifest, OPENCODE_RUNE);
    assert!(
        rev.len() == 40
            && rev
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "pin opencode-rune to a full commit: {rev:?}"
    );
    let prefix = format!("git+{OPENCODE_RUNE}");
    for package in packages() {
        let source = field(&package, "source");
        if source.starts_with(&prefix) {
            assert_eq!(
                source,
                format!("{prefix}?rev={rev}#{rev}"),
                "{} is not at the pinned opencode-rune commit; run \
                 `cargo update --manifest-path clients/rune/Cargo.toml -p session-view`",
                field(&package, "name")
            );
        }
    }
}

#[test]
fn opencode_rune_pins_our_rune() {
    let manifest = manifest();
    let ours = one_rev(&manifest, UPSTREAM);
    let commit = one_rev(&manifest, OPENCODE_RUNE);
    let remedy = |theirs: &str| {
        format!(
            "opencode-rune {commit} pins Rune {theirs}, but phux-rune pins Rune {ours}. \
             Bump them together: move the opencode-rune rev in clients/rune/Cargo.toml to a \
             commit whose root Cargo.toml pins Rune {ours} (or move every Rune pin to \
             {theirs}), then run `cargo update --manifest-path clients/rune/Cargo.toml \
             -p session-view -p rune`."
        )
    };
    // What Cargo resolved from that commit: a Rune crate at another revision
    // is a second package, which a dependency names with its source.
    let prefix = format!("git+{OPENCODE_RUNE}");
    for package in packages()
        .iter()
        .filter(|p| field(p, "source").starts_with(&prefix))
    {
        let deps = package.get("dependencies").and_then(Value::as_array);
        for dep in deps.into_iter().flatten().filter_map(Value::as_str) {
            if let Some(theirs) = locked_rev(dep, UPSTREAM).filter(|rev| *rev != ours) {
                panic!(
                    "{} depends on {dep}: {}",
                    field(package, "name"),
                    remedy(theirs)
                );
            }
        }
    }
    // The commit's own manifest, once a build has checked it out.
    if let Some(theirs) = checked_out_rune_rev(&commit) {
        assert!(theirs == ours, "{}", remedy(&theirs));
    }
}

#[test]
fn psychoscript_is_the_commit_our_rune_names() {
    let manifest = manifest();
    assert!(
        entries_of(&manifest, PSYCHOSCRIPT).is_empty(),
        "name psychoscript only through rune-psychoscript: Rune's workspace pins it"
    );
    let ours = one_rev(&manifest, UPSTREAM);
    let specs = rune_entries(&manifest)
        .remove("rune-psychoscript")
        .unwrap_or_default();
    assert!(
        !specs.is_empty()
            && specs
                .iter()
                .all(|spec| spec.get("optional").and_then(Value::as_bool) == Some(true)),
        "rune-psychoscript is only for the plugin-ui feature"
    );
    let prefix = format!("git+{PSYCHOSCRIPT}");
    let packages = packages();
    let locked: BTreeSet<&str> = packages
        .iter()
        .map(|package| field(package, "source"))
        .filter(|source| source.starts_with(&prefix))
        .collect();
    assert_eq!(locked.len(), 1, "psychoscript at one commit: {locked:?}");
    let theirs = locked
        .iter()
        .find_map(|source| locked_rev(source, PSYCHOSCRIPT))
        .unwrap_or_default();
    // Cargo resolved rune-psychoscript from our Rune pin, and its engine
    // from the commit that pin names.
    for package in packages
        .iter()
        .filter(|package| field(package, "name") == "rune-psychoscript")
    {
        assert_eq!(
            locked_rev(field(package, "source"), UPSTREAM),
            Some(ours.as_str()),
            "rune-psychoscript is not at our Rune pin"
        );
    }
    // Rune's own root manifest at our pin, once a build has checked it out.
    if let Some(named) = checked_out_manifest("rune", &ours)
        .as_ref()
        .and_then(|rune| workspace_rev(rune, "psychoscript"))
    {
        assert_eq!(
            named, theirs,
            "Rune {ours} pins psychoscript {named}, but Cargo.lock holds {theirs}; run \
             `cargo update --manifest-path clients/rune/Cargo.toml -p rune-psychoscript`"
        );
    }
}

#[test]
fn a_locked_source_names_its_commit() {
    let url = "https://github.com/anomalyco/rune";
    assert_eq!(
        locked_rev("git+https://github.com/anomalyco/rune?rev=abc#abc", url),
        Some("abc")
    );
    assert_eq!(
        locked_rev(
            "rune 0.0.1 (git+https://github.com/anomalyco/rune?rev=def#def)",
            url
        ),
        Some("def")
    );
    assert_eq!(locked_rev("rune", url), None);
    assert_eq!(
        locked_rev(
            "git+https://github.com/anomalyco/opencode-rune?rev=abc#abc",
            url
        ),
        None
    );
}
