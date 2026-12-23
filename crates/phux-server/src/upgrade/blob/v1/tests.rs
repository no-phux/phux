//! What the blob carries from other crates, against those crates' own serde
//! derives, which 1.x wrote it with. See [`crate::org_store::v1::tests`].

use std::error::Error;

use phux_agent_session::asked::AskedState;
use phux_agent_session::session::NativeAppendAccepted;
use phux_agent_session::state::Marks;
use phux_core::PrincipalId;
use phux_protocol::native_agent as native;
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use serde_json::Value;

use crate::org_store::v1::Stored;
use crate::org_store::v1::tests::mutate::{Before, each_edit, edits, mutated, same_as_before};
use crate::org_store::v1::tests::{cases, crate_path};

type Checked = Result<(), Box<dyn Error>>;

/// Everything at `path` in the frozen blobs; `*` is every element or value.
fn carried(path: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(crate_path("tests/fixtures/upgrade-blob"))? {
        let blob: Value = serde_json::from_slice(&std::fs::read(entry?.path())?)?;
        let mut at = vec![&blob];
        for step in path.split('.') {
            at = at
                .into_iter()
                .flat_map(|value| children(value, step))
                .collect();
        }
        let filled = at.into_iter().filter(|value| !value.is_null());
        found.extend(filled.map(ToString::to_string));
    }
    assert!(!found.is_empty(), "no blob fixture fills {path}");
    Ok(found)
}

fn children<'a>(value: &'a Value, step: &str) -> Vec<&'a Value> {
    match (step, value) {
        ("*", Value::Array(items)) => items.iter().collect(),
        ("*", Value::Object(fields)) => fields.values().collect(),
        _ => value.get(step).into_iter().collect(),
    }
}

/// As the tests of random and of each single edit hold the store's rows.
#[test]
fn random_carried_values_read_and_write_as_before() -> Checked {
    fn check<T>(path: &str) -> Checked
    where
        T: Before + Stored<Row: serde::Serialize + serde::de::DeserializeOwned>,
    {
        let samples = carried(path)?;
        for text in samples.iter().flat_map(|text| each_edit(text)) {
            same_as_before::<T>(&text)?;
        }
        proptest!(cases(2_000), |(at: prop::sample::Index, edits in edits())| {
            let text = mutated(&samples, at.index(samples.len()), &edits);
            same_as_before::<T>(&text).map_err(TestCaseError::fail)?;
        });
        Ok(())
    }
    check::<phux_core::Authority>("org.authority")?;
    check::<PrincipalId>("delegations.*.on_behalf_of")?;
    check::<AskedState>("panes.*.asked")?;
    check::<Marks>("panes.*.agent_record.marks")?;
    check::<phux_terminal_api::handoff::RedactedToken>("panes.*.program_resume_token")?;
    check::<NativeAppendAccepted>("agent_sessions.*.native_publications.*")?;
    check::<native::SpawnNativeAgent>("native_agents.*.launch")?;
    check::<phux_protocol::ResourceId>("native_agents.*.agent")?;
    check::<native::NativeCommand>("native_agents.*.operations.*.command")?;
    check::<native::NativeCommandResult>("native_agents.*.operations.*.result")?;
    check::<native::NativePublicationReceipt>("native_agents.*.publications.*.receipt")?;
    check::<native::NativeView>("native_agents.*.view")
}

/// The newest blob fixture is exactly what a release writes, a newline added.
#[test]
fn the_newest_blob_is_written_back_byte_for_byte() -> Checked {
    let dir = std::fs::read_dir(crate_path("tests/fixtures/upgrade-blob"))?;
    let paths = dir.map(|entry| Ok(entry?.path()));
    let newest = paths
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .max();
    let frozen = std::fs::read(newest.ok_or("no blob fixture")?)?;
    let mut written = crate::upgrade::blob::StateBlob::from_bytes(&frozen)?.to_bytes()?;
    written.push(b'\n');
    assert!(written == frozen, "{}", String::from_utf8_lossy(&written));
    Ok(())
}

/// Values no fixture holds, and the reserved key.
#[test]
fn values_no_fixture_holds_read_as_before() -> Checked {
    for source in ["scrape", "sentinel", "hook", "stream", "newer"] {
        let payload = r#"{"id":"","question":"q","suggestions":[],"elapsed_seconds":null}"#;
        same_as_before::<AskedState>(&format!(r#"{{"source":"{source}","payload":{payload}}}"#))?;
    }
    same_as_before::<phux_protocol::ResourceId>(r#"{"Satellite":{"host":"mini","id":4}}"#)?;
    for digit in ["a", "b", "é", "ab"] {
        let key = format!("\"{}\"", digit.repeat(26));
        same_as_before::<phux_protocol::ids::ResourceKey>(&key)?;
        same_as_before::<phux_protocol::ids::AuthorityId>(&key)?;
    }
    Ok(())
}

/// A publication's absent receipt and view read as none, but a publication
/// written as a bare array must hold them.
#[test]
fn a_publication_without_its_optional_fields_reads_as_before() {
    let read = |text: &str| {
        serde_json::from_str(text)
            .map(super::super::NativePublication::from_row)
            .map_err(|error| error.to_string())
    };
    let bare = super::super::NativePublication {
        id: 1,
        fingerprint: "f".to_owned(),
        receipt: None,
        view: None,
    };
    assert_eq!(read(r#"{"id":1,"fingerprint":"f"}"#), Ok(bare.clone()));
    assert_eq!(read(r#"[1,"f",null,null]"#), Ok(bare));
    let short = "invalid length 2, expected struct NativePublication with 4 elements";
    assert_eq!(
        read(r#"[1,"f"]"#),
        Err(format!("{short} at line 1 column 7"))
    );
}

/// Every field of another crate's type goes through `as_row`. Without it the
/// blob would still read and write today, and change when that crate does.
#[test]
fn no_carried_field_is_written_with_another_crates_names() -> Checked {
    let read = |file: &str| std::fs::read_to_string(crate_path(file));
    let sources = [
        read("src/upgrade/blob.rs")?,
        read("src/upgrade/blob/native.rs")?,
        read("src/upgrade/blob/server.rs")?,
    ];
    // The blob's own types: those it derives serde for.
    let own: Vec<&str> = sources
        .iter()
        .flat_map(|source| source.split("#[derive(").skip(1))
        .filter(|item| {
            item.lines()
                .next()
                .is_some_and(|derives| derives.contains("Serialize"))
        })
        .filter_map(|item| item.lines().nth(1))
        .filter_map(|line| {
            line.strip_prefix("pub struct ")
                .or_else(|| line.strip_prefix("pub enum "))
        })
        .filter_map(|rest| rest.split([' ', '<', '(']).next())
        .collect();
    let plain = [
        "Vec", "Option", "String", "PathBuf", "RawFd", "BTreeMap", "VecDeque", "Box", "Self",
    ];
    let (mut converted, mut bare) = (0, Vec::new());
    for source in &sources {
        let (mut stored_type, mut as_row) = (false, false);
        for line in source.lines().map(str::trim) {
            if line.starts_with("#[derive(") {
                stored_type = line.contains("Serialize");
            }
            as_row |= line.starts_with("#[serde(") && line.contains("with = \"as_row\"");
            let field = line
                .strip_prefix("pub ")
                .filter(|_| stored_type && line.ends_with(','));
            let Some((name, stored)) = field.and_then(|field| field.split_once(": ")) else {
                continue;
            };
            let foreign = stored
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| word.starts_with(char::is_uppercase))
                .any(|word| !plain.contains(&word) && !own.contains(&word));
            converted += usize::from(foreign && as_row);
            if foreign != as_row {
                bare.push(name.to_owned());
            }
            as_row = false;
        }
    }
    assert!(bare.is_empty(), "stored in another crate's words: {bare:?}");
    assert_eq!(converted, 27, "the check lost sight of the fields");
    Ok(())
}
