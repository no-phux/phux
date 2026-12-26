use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::{Path, PathBuf};

use phux_core::block::{Alias, Block, BlockKey, Model, Party, Rows, TabKey};
use phux_core::{Org, ResourceKey, SessionKey, Stamp};
use proptest::prelude::*;
use proptest::strategy::ValueTree as _;
use proptest::test_runner::TestCaseError;

use super::*;
use crate::legacy1::{block_key, tab_key};
use crate::org_store::v2::Store;
use crate::org_store::{OrgStore as _, SqliteOrgStore};

mod arriving;
mod each;
mod lifelike;
mod org;
mod previewing;
mod reading;
mod world;

type Checked<T = ()> = Result<T, Box<dyn Error>>;

/// What the config would run in `mirror-app`.
fn standing() -> Standing {
    let command = ["phux", "agent", "surface", "mirror", "App"];
    let command = command.map(str::to_owned).to_vec();
    BTreeMap::from([("mirror-app".to_owned(), command)])
}

fn source(what: &str) -> Source {
    Source {
        what: what.to_owned(),
        files: "/tmp/org".into(),
    }
}

fn of(org: &Org) -> Old {
    Old::of(org, 40, Live::default(), source("test"))
}

/// Write `org` as a 1.x server does, and take a copy as an upgrade does.
fn stored(org: &Org, dir: &Path) -> Checked<PathBuf> {
    let path = dir.join("v1.sqlite3");
    let mut store = SqliteOrgStore::open(&path)?;
    store.import(org)?;
    store.commit(&phux_core::Transition::default(), 40, Stamp(1))?;
    Ok(phux_work::snapshot::snapshot(
        &path,
        &dir.join("copies"),
        "convert",
    )?)
}

/// Every 1.x key is a 2.0 key or is named in the report, and nothing in 2.0
/// comes from nowhere.
fn every_old_key_is_accounted_for(old: &Old, new: &Converted) -> Result<(), String> {
    let rows = &new.seed.rows;
    let mut blocks: BTreeSet<_> = rows.blocks.iter().map(|b| b.key).collect();
    let mut sessions: BTreeSet<_> = rows.sessions.iter().map(|s| s.key).collect();
    let mut tabs: BTreeSet<_> = rows.tabs.iter().map(|t| t.key).collect();
    let mut standing = BTreeSet::new();
    for note in &new.report.notes {
        match note {
            Note::PartOf { tree, .. } => drop(blocks.insert(tree.key.0)),
            Note::Standing { session, blocks: b } => {
                standing.insert(session.name.clone());
                blocks.extend(b.iter().map(|block| block.key.0));
            }
            Note::EmptySession { session } => drop(sessions.insert(session.key.0)),
            Note::EmptyTab { tab } | Note::JoinedTab { tab, .. } => drop(tabs.insert(tab.key.0)),
            _ => {}
        }
    }
    for resource in old.org.resources() {
        let key = block_key(resource.key);
        if !blocks.contains(&key) {
            return Err(format!("block {key} is gone"));
        }
    }
    for session in old.org.sessions() {
        if standing.contains(&session.name) {
            continue;
        }
        if !sessions.contains(&session.key) {
            return Err(format!("session {} is gone", session.key));
        }
        let layout = session
            .arrangement
            .and_then(|key| old.org.arrangement(&key));
        for group in layout.map_or(&[][..], |layout| &layout.groups) {
            let key = tab_key(session.key, group.id);
            if !tabs.contains(&key) {
                return Err(format!("tab {key} is gone"));
            }
        }
    }
    let known: BTreeSet<_> = old.org.resources().map(|r| block_key(r.key)).collect();
    let made = |block: &&Block| super::convert::is_here(block) && !known.contains(&block.key);
    if let Some(block) = rows.blocks.iter().find(made) {
        return Err(format!("block {} was never there", block.key));
    }
    Ok(())
}

/// A person can't look up a key. Only a session that had no usable name shows
/// one, because it is its name now.
fn no_key_is_shown(new: &Converted) -> Result<(), String> {
    for note in &new.report.notes {
        let text = note.to_string();
        // Nor may anything stored move the cursor or start a line.
        if text.chars().any(char::is_control) {
            return Err(format!("{text:?}"));
        }
        let mut words = text.split(|c: char| !c.is_ascii_alphanumeric());
        let is_key = |word: &str| word.len() == 26 && word.parse::<SessionKey>().is_ok();
        if !matches!(note, Note::RenamedSession { .. }) && words.any(is_key) {
            return Err(text);
        }
    }
    Ok(())
}

/// What a person can tell from the numbers they know.
fn numbers_are_kept(old: &Old, new: &Converted) -> Result<(), String> {
    let changed = new.report.notes.iter().filter_map(|note| match note {
        Note::Renumbered { block, .. } => Some(block.key.0),
        _ => None,
    });
    let changed: BTreeSet<_> = changed.collect();
    let rows = &new.seed.rows;
    for block in &rows.blocks {
        let key = ResourceKey::from_bytes(*block.key.as_bytes());
        let old = old.org.resource(&key).and_then(|old| old.launch.as_ref());
        let Some(phux_core::LaunchSpec::Terminal(launch)) = old else {
            continue;
        };
        let was = launch.pane_id.map(Alias);
        if was.is_some_and(|was| was != block.alias) != changed.contains(&block.key) {
            return Err(format!("{} was {was:?}, is {:?}", block.key, block.alias));
        }
        let parent = launch.parent.filter(|n| *n < u32::MAX / 4).map(Alias);
        if parent.is_some_and(|parent| parent >= rows.next_alias) {
            return Err(format!("{parent:?} may be given out again"));
        }
    }
    Ok(())
}

#[test]
fn any_1x_records_convert_and_every_key_is_accounted_for() {
    let config = ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(3_000)
    };
    proptest!(config, |(plan in org::plan())| {
        let fail = |error: String| TestCaseError::fail(error);
        let old = of(&org::org(&plan).map_err(|error| fail(error.to_string()))?);
        let new = convert(&old, &standing()).map_err(|error| fail(error.to_string()))?;
        every_old_key_is_accounted_for(&old, &new).map_err(fail)?;
        numbers_are_kept(&old, &new).map_err(fail)?;
        no_key_is_shown(&new).map_err(fail)?;
        prop_assert!(Model::load(new.seed.rows.clone()).is_ok());
        prop_assert_eq!(new.report.before, Counts::of(&old.org));
        prop_assert_eq!(new.seed.claimed.len(), old.org.receipts().count());
        let bytes: BTreeSet<_> = new.seed.payloads.keys().copied().collect();
        let here = new.seed.rows.blocks.iter().filter(|b| super::convert::is_here(b));
        prop_assert_eq!(bytes, here.map(|b| b.key).collect::<BTreeSet<_>>());
    });
}

/// The random records are worth something only while they have in them what
/// 2.0 has no place for.
#[test]
fn random_records_reach_what_must_change() -> Checked {
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut said: BTreeMap<String, usize> = BTreeMap::new();
    for _ in 0..1_500 {
        let plan = org::plan().new_tree(&mut runner);
        let plan = plan.map_err(|why| why.to_string())?.current();
        let new = convert(&of(&org::org(&plan)?), &standing())?;
        for note in &new.report.notes {
            let what = serde_json::to_value(note)?["what"].to_string();
            *said.entry(what).or_default() += 1;
        }
    }
    for what in [
        "part_of",
        "joined_tab",
        "standing",
        "not_standing",
        "empty_session",
        "empty_tab",
        "only_first_spot",
        "moved_to_parent",
        "on_its_own",
        "nothing_to_show",
        "renamed_session",
        "renamed_tab",
        "renamed_block",
        "renumbered",
        "same_conversation",
        "old_command",
        "remote",
    ] {
        let times = said
            .get(&format!("\"{what}\""))
            .copied()
            .unwrap_or_default();
        assert!(times >= 5, "{what} came {times} times: {said:?}");
    }
    Ok(())
}

/// The store and a live server's records are converted apart.
#[test]
fn a_store_and_the_records_it_came_from_convert_alike() {
    let config = ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(40)
    };
    proptest!(config, |(plan in org::plan())| {
        let fail = |error: Box<dyn Error>| TestCaseError::fail(error.to_string());
        let org = org::org(&plan).map_err(fail)?;
        let dir = tempfile::tempdir()?;
        let copy = stored(&org, dir.path()).map_err(fail)?;
        let read = Old::read(&copy, source("test")).map_err(|e| fail(e.into()))?;
        let read = convert(&read, &standing()).map_err(|e| fail(e.into()))?;
        let live = convert(&of(&org), &standing()).map_err(|e| fail(e.into()))?;
        prop_assert_eq!(&read.report, &live.report);
        prop_assert_eq!(&read.seed.rows, &live.seed.rows);
        prop_assert_eq!(&read.seed.payloads, &live.seed.payloads);
        prop_assert_eq!(&read.seed.claimed, &live.seed.claimed);
        prop_assert_eq!(read.seed.journal_seq, 40);
    });
}

/// The frozen store of a release, which has every awkward shape there was.
fn frozen(dir: &Path) -> Checked<PathBuf> {
    let fixtures = phux_frozen::sqlite::Store::new("org-store").fixtures()?;
    let path = dir.join("frozen.sqlite3");
    fixtures.last().ok_or("no fixture")?.restore(&path)?;
    Ok(path)
}

#[test]
fn converting_twice_gives_identical_bytes() -> Checked {
    let dir = tempfile::tempdir()?;
    let path = frozen(dir.path())?;
    let before = std::fs::read(&path)?;
    let mut made = Vec::new();
    for name in ["a", "b"] {
        let old = Old::read(&path, source("v1.sqlite3 at 7"))?;
        let new = convert(&old, &Standing::new())?;
        let at = dir.path().join(name);
        std::fs::create_dir(&at)?;
        // Beside the 1.x store, as it will be.
        std::fs::copy(&path, at.join("v1.sqlite3"))?;
        let at = at.join("v2.sqlite3");
        let store = Store::create(&at, &new.seed, Stamp(9))?;
        drop(store);
        made.push((std::fs::read(&at)?, serde_json::to_string(&new.report)?));
        let opened = Store::open(&at, Stamp(9))?;
        assert!(!opened.mended, "{:?}", opened.unseen);
        assert_eq!(
            opened.model,
            Model::load(new.seed.rows.clone()).map_err(|b| format!("{b:?}"))?
        );
        for (block, payload) in &new.seed.payloads {
            assert_eq!(opened.store.payload(*block)?.as_ref(), Some(payload));
        }
        assert_eq!(opened.claimed, new.seed.claimed);
    }
    assert_eq!(made[0], made[1]);
    // It was only read, and nothing was made beside it.
    assert_eq!(std::fs::read(&path)?, before);
    let beside = std::fs::read_dir(dir.path())?.count();
    assert_eq!(beside, 3, "the store and the two directories");
    Ok(())
}

#[test]
fn a_released_store_converts_and_says_what_changed() -> Checked {
    let dir = tempfile::tempdir()?;
    let old = Old::read(&frozen(dir.path())?, source("test"))?;
    let new = convert(&old, &Standing::new())?;
    every_old_key_is_accounted_for(&old, &new)?;
    numbers_are_kept(&old, &new)?;
    no_key_is_shown(&new)?;
    let text = new.report.to_string();
    for said in [
        "that is its only spot now",
        "it moved to session",
        "Connect it again",
        "named only by a number",
        "remembered as done",
        "mail, claims, missions and decisions",
        "saved scrollback",
    ] {
        assert!(text.contains(said), "{said}:\n{text}");
    }
    // What is said never shows what someone keeps secret.
    for secret in ["TOKEN", "super-secret"] {
        assert!(!text.contains(secret), "{text}");
    }
    Ok(())
}

fn block(rows: &Rows, key: ResourceKey) -> Checked<&Block> {
    let key = block_key(key);
    let found = rows.blocks.iter().find(|block| block.key == key);
    found.ok_or_else(|| format!("no block {key}").into())
}

fn tab_blocks(rows: &Rows) -> BTreeMap<TabKey, Vec<BlockKey>> {
    let tabs = rows.tabs.iter();
    tabs.map(|tab| (tab.key, tab.blocks().collect())).collect()
}

fn session_named(rows: &Rows, name: &str) -> Option<SessionKey> {
    let mut sessions = rows.sessions.iter();
    sessions.find(|s| s.name == name).map(|s| s.key)
}

fn is_principal(block: &Block) -> bool {
    matches!(block.started_by.party.known(), Some(Party::Principal(_)))
}
