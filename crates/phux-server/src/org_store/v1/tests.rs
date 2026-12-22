//! The rows against the types they were copied from.
//!
//! While `phux-core` still has the serde derives 1.x stored through, they are
//! the oracle: [`mutate::same_as_before`] puts one text through both. A type
//! that changes there loses that comparison; the frozen fixtures stay.

use std::error::Error;
use std::path::PathBuf;

use phux_core::{
    Arrangement, Delta, LayoutNode, Receipt, Resource, Session, Stamp, TerminalLaunch, Transition,
};
use phux_frozen::sqlite::Store;
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use rusqlite::Connection;

use super::*;
use crate::org_store::{OrgStore as _, SqliteOrgStore};
use mutate::{Edit, edits, mutated, same_as_before};

pub(crate) mod mutate;

type Checked = Result<(), Box<dyn Error>>;

/// `count` cases; a failure prints its input and writes no file.
pub(crate) fn cases(count: u32) -> ProptestConfig {
    ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(count)
    }
}

/// Every JSON text of `column` in the frozen stores, as it was written.
fn frozen_rows(table: &str, column: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let mut rows = Vec::new();
    for fixture in Store::new("org-store").fixtures()? {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("v1.sqlite3");
        fixture.restore(&path)?;
        let conn = Connection::open(&path)?;
        let mut statement = conn.prepare(&format!("SELECT {column} FROM {table}"))?;
        for text in statement.query_map([], |row| row.get(0))? {
            rows.push(text?);
        }
    }
    assert!(!rows.is_empty(), "no frozen {table}");
    Ok(rows)
}

/// Every element of the frozen JSON arrays, or files, `phux-core` keeps.
fn frozen_core(format: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let dir = crate_path("../phux-core/tests/fixtures/frozen").join(format);
    let mut texts = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        match serde_json::from_slice(&std::fs::read(entry?.path())?)? {
            serde_json::Value::Array(items) => texts.extend(items.iter().map(ToString::to_string)),
            item => texts.push(item.to_string()),
        }
    }
    assert!(!texts.is_empty(), "no frozen {format}");
    Ok(texts)
}

fn receipts() -> Result<Vec<String>, Box<dyn Error>> {
    let mut texts = frozen_core("org-receipts")?;
    texts.extend(frozen_rows("receipts", "receipt")?);
    Ok(texts)
}

/// `path` in this crate, found when the test runs: a built test may come from
/// another checkout's cache.
pub(crate) fn crate_path(path: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default()).join(path)
}

/// Every frozen row comes back byte for byte through the format's own types,
/// and those types name no other crate, so nothing `phux-core` renames can
/// reach a stored byte.
#[test]
fn core_type_names_do_not_reach_the_store() -> Checked {
    fn unchanged<T: Stored<Row: Row>>(rows: Vec<String>) -> Checked {
        for text in rows {
            let row: T::Row = serde_json::from_str(&text)?;
            assert_eq!(serde_json::to_string(&T::from_row(row).to_row())?, text);
        }
        Ok(())
    }
    unchanged::<Session>(frozen_rows("sessions", "record")?)?;
    unchanged::<Resource>(frozen_rows("resources", "record")?)?;
    unchanged::<Arrangement>(frozen_rows("arrangements", "record")?)?;
    let (receipts, newer): (Vec<_>, Vec<_>) = frozen_rows("receipts", "receipt")?
        .into_iter()
        .partition(|text| serde_json::from_str::<super::Receipt>(text).is_ok());
    assert_eq!(
        newer.len(),
        1,
        "only the row a newer image wrote: {newer:?}"
    );
    unchanged::<Receipt>(receipts)?;

    for file in ["key", "launch", "receipts", "records"] {
        names_no_other_crate(&format!("src/org_store/v1/{file}.rs"))?;
    }
    names_no_other_crate("src/upgrade/blob/v1.rs")
}

/// The definitions in `file` use only std, serde and each other.
fn names_no_other_crate(file: &str) -> Checked {
    let source = std::fs::read_to_string(crate_path(file))?;
    let code = source.lines().filter(|line| !line.trim().starts_with("//"));
    let named: Vec<_> = code.filter(|line| line.contains("phux_")).collect();
    assert!(named.is_empty(), "{file} stores {named:?}");
    Ok(())
}

/// The indexed columns are part of the format too. Today they are the names
/// `phux-core` shows in logs, which may change.
#[test]
fn the_columns_spell_what_they_always_have() -> Checked {
    let columns = |table: &str, name: &str, column: &str| -> Result<Vec<_>, Box<dyn Error>> {
        frozen_rows(
            table,
            &format!("json_extract(record, '{name}') || '=' || {column}"),
        )
    };
    for row in columns("sessions", "$.lifetime", "lifetime")? {
        let (record, column) = row.split_once('=').ok_or("no column")?;
        let row: SessionLifetime = serde_json::from_value(record.into())?;
        assert_eq!(row.column(), column);
    }
    for row in columns("resources", "$.kind", "kind")? {
        let (record, column) = row.split_once('=').ok_or("no column")?;
        let row: ResourceKind = serde_json::from_value(record.into())?;
        assert_eq!(row.column(), column);
    }
    let running = "resources WHERE exec_state IS NOT NULL";
    for row in columns(running, "$.activation.state", "exec_state")? {
        let (record, column) = row.split_once('=').ok_or("no column")?;
        let row: ExecState = serde_json::from_value(record.into())?;
        assert_eq!(row.column(), column);
    }
    Ok(())
}

/// A row that cannot be read back is refused before it is written, in the
/// words it always was.
#[test]
fn a_ratio_json_cannot_hold_is_refused_as_before() -> Checked {
    for text in frozen_rows("arrangements", "record")? {
        let mut arrangement: Arrangement = serde_json::from_str(&text)?;
        for group in &mut arrangement.groups {
            group
                .tree
                .for_each_ratio_mut(&mut |ratio| *ratio = f32::NAN);
        }
        let split = |group: &phux_core::Group| matches!(group.tree, LayoutNode::Split { .. });
        let splits = arrangement.groups.iter().any(split);
        let old = serde_json::to_string(&arrangement)?;
        assert_eq!(serde_json::to_string(&arrangement.to_row())?, old);
        same_as_before::<Arrangement>(&old)?;
        assert_eq!(serde_json::from_str::<Arrangement>(&old).is_err(), splits);
    }
    Ok(())
}

/// The store reads such a row back before it commits, so nothing is stored.
#[test]
fn a_layout_that_would_not_load_is_not_committed() -> Checked {
    let dir = tempfile::tempdir()?;
    let mut store = SqliteOrgStore::open(&dir.path().join("v1.sqlite3"))?;
    let samples = frozen_rows("arrangements", "record")?;
    let split = samples.iter().find(|text| text.contains("ratio"));
    let mut arrangement: Arrangement = serde_json::from_str(split.ok_or("no split")?)?;
    for group in &mut arrangement.groups {
        group
            .tree
            .for_each_ratio_mut(&mut |ratio| *ratio = f32::NAN);
    }
    let put = Transition {
        deltas: vec![Delta::PutArrangement(arrangement)],
        ..Transition::default()
    };
    let refused = store
        .commit(&put, 1, Stamp(1))
        .map_err(|error| error.to_string());
    let refused = refused.err().unwrap_or_default();
    let reason = "org store record codec: invalid type: null, expected f32 at line 1 column ";
    assert!(refused.starts_with(reason), "{refused}");
    assert_eq!(store.count("arrangements")?, 0);
    Ok(())
}

/// A launch only `phux-core` knows fails the commit; it is not stored as
/// something else.
#[test]
fn a_launch_without_a_row_is_refused() {
    let refused = serde_json::to_string(&LaunchSpec::Unstored).map_err(|error| error.to_string());
    let named = "the enum variant LaunchSpec::Unstored cannot be serialized".to_owned();
    assert_eq!(refused, Err(named));
}

#[test]
fn keys_are_spelled_as_core_spells_them() {
    proptest!(cases(1_000), |(bytes: [u8; 16], junk in "\\PC{0,3}[a-zA-Z2-7]{22,27}")| {
        let key = phux_core::ResourceKey::from_bytes(bytes);
        let text = serde_json::to_string(&key)?;
        prop_assert_eq!(&serde_json::to_string(&key.to_row())?, &text);
        for text in [text.to_uppercase(), serde_json::to_string(&junk)?, text] {
            same_as_before::<phux_core::ResourceKey>(&text).map_err(TestCaseError::fail)?;
        }
    });
}

/// Random edits to the frozen rows: whatever the old types made of the text,
/// a value or an error, these make the same, and write it the same.
#[test]
fn random_rows_read_and_write_as_before() -> Checked {
    fn check<T>(count: u32, samples: &[String])
    where
        T: mutate::Before + Stored<Row: Row>,
    {
        proptest!(cases(count), |(at: prop::sample::Index, edits in edits())| {
            let text = mutated(samples, at.index(samples.len()), &edits);
            same_as_before::<T>(&text).map_err(TestCaseError::fail)?;
        });
    }
    check::<Session>(4_000, &frozen_rows("sessions", "record")?);
    check::<Resource>(6_000, &frozen_rows("resources", "record")?);
    check::<Arrangement>(4_000, &frozen_rows("arrangements", "record")?);
    check::<Receipt>(10_000, &receipts()?);

    // Not a row by itself, but the fixtures of the launches 1.x has had.
    for text in frozen_core("terminal-launch")? {
        same_as_before::<TerminalLaunch>(&text)?;
    }
    Ok(())
}

#[test]
fn each_field_missing_or_wrong_reads_as_before() -> Checked {
    fn check<T: mutate::Before + Stored<Row: Row>>(samples: &[String]) -> Checked {
        for text in samples.iter().flat_map(|text| mutate::each_edit(text)) {
            same_as_before::<T>(&text)?;
        }
        Ok(())
    }
    check::<Session>(&frozen_rows("sessions", "record")?)?;
    check::<Resource>(&frozen_rows("resources", "record")?)?;
    check::<Arrangement>(&frozen_rows("arrangements", "record")?)?;
    check::<Receipt>(&receipts()?)
}

/// The edits are worth something only if many still read.
#[test]
fn random_edits_leave_both_readable_and_unreadable_rows() -> Checked {
    let samples = receipts()?;
    let (mut read, mut refused) = (0, 0);
    for at in 0..samples.len() {
        for seed in 0..40_u32 {
            let edits = [Edit::from_seed(seed.wrapping_mul(0x9E37_79B9))];
            match serde_json::from_str::<Receipt>(&mutated(&samples, at, &edits)) {
                Ok(_) => read += 1,
                Err(_) => refused += 1,
            }
        }
    }
    assert!(
        read > 200 && refused > 200,
        "{read} read, {refused} refused"
    );
    Ok(())
}
