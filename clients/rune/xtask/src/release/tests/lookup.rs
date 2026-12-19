//! The bump lookup across the actual subprocess and JSON boundary, without
//! contacting GitHub (was `scripts/test_release_open.py`).

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use serde_json::{Value, json};

use super::super::{Shell as _, System, Train};

struct Lookup {
    _dir: tempfile::TempDir,
    root: PathBuf,
    env: Vec<(String, String)>,
}

impl Lookup {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("release lookup ")
            .tempdir()
            .unwrap();
        let root = dir.path().to_path_buf();
        // A concurrent fork can inherit a newly written executable's writer
        // and cause ETXTBSY on Linux. Keep only the data files per test.
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/src/release/tests/fixtures");
        assert!(!fixtures.contains(':'), "gh needs a single PATH entry");
        let env = vec![
            ("PATH".to_owned(), fixtures.to_owned()),
            (
                "LOOKUP_RESPONSE".to_owned(),
                root.join("response.json").display().to_string(),
            ),
            (
                "LOOKUP_ARGS".to_owned(),
                root.join("arguments.txt").display().to_string(),
            ),
        ];
        Self {
            _dir: dir,
            root,
            env,
        }
    }

    fn set(&mut self, key: &str, value: &str) {
        self.env.push((key.to_owned(), value.to_owned()));
    }

    fn invoke(&self, payload: &Value) -> Result<Option<Value>> {
        std::fs::write(self.root.join("response.json"), payload.to_string()).unwrap();
        let mut sh = System {
            env: Some(self.env.clone()),
        };
        let mut train = Train {
            sh: &mut sh,
            root: self.root.clone(),
            env: HashMap::default(),
            now: 0,
            printed: Vec::new(),
        };
        let result = train.open_bump_pr();
        let args = std::fs::read_to_string(self.root.join("arguments.txt"))
            .unwrap_or_else(|err| panic!("missing gh arguments: {err}; lookup: {result:#?}"));
        // The fake `gh` records the arguments after its own name.
        assert_eq!(args.lines().collect::<Vec<_>>(), super::lookup_call()[1..]);
        result
    }
}

fn pr(number: i64, cross: bool) -> Value {
    json!({ "number": number, "isDraft": true, "headRefOid": "a".repeat(40), "isCrossRepository": cross })
}

fn message(result: Result<Option<Value>>) -> String {
    format!("{:#}", result.unwrap_err())
}

#[test]
fn the_fake_gh_refuses_anything_but_the_lookup() {
    let lookup = Lookup::new();
    let mut sh = System {
        env: Some(lookup.env),
    };
    assert_eq!(sh.run(&["gh", "pr", "merge"]).unwrap().code, 99);
}

#[test]
fn no_open_bump_is_an_empty_array_not_empty_json() {
    assert_eq!(Lookup::new().invoke(&json!([])).unwrap(), None);
}

#[test]
fn same_repository_bump_is_preserved_including_opaque_extra_fields() {
    let mut own = pr(42, false);
    own["futureField"] = json!({ "opaque": "kept" });
    assert_eq!(
        Lookup::new().invoke(&json!([own.clone()])).unwrap(),
        Some(own)
    );
}

#[test]
fn matching_fork_is_not_armed_and_does_not_hide_own_bump() {
    let own = pr(43, false);
    assert_eq!(
        Lookup::new()
            .invoke(&json!([pr(42, true), own.clone()]))
            .unwrap(),
        Some(own)
    );
}

#[test]
fn only_matching_forks_means_no_own_bump() {
    assert_eq!(Lookup::new().invoke(&json!([pr(42, true)])).unwrap(), None);
}

#[test]
fn unexpected_container_fails_closed() {
    for payload in [Value::Null, json!({}), Value::from("unexpected")] {
        assert!(Lookup::new().invoke(&payload).is_err(), "{payload:?}");
    }
}

#[test]
fn missing_or_unsupported_repository_identity_fails_closed() {
    let mut records = vec![Value::Null, json!({})];
    for value in [
        Value::Null,
        Value::from("false"),
        Value::from(0),
        Value::from(1),
    ] {
        let mut record = pr(42, false);
        record["isCrossRepository"] = value;
        records.push(record);
    }
    for record in records {
        assert!(
            Lookup::new().invoke(&json!([record])).is_err(),
            "{record:?}"
        );
    }
}

#[test]
fn failed_gh_does_not_masquerade_as_no_open_bump() {
    let mut lookup = Lookup::new();
    lookup.set("LOOKUP_FAIL", "1");
    lookup.set("LOOKUP_FAIL_STDOUT", "partial gh body");
    let message = message(lookup.invoke(&json!([])));
    for wanted in [
        "gh pr list",
        "exited 7",
        "gh: lookup refused",
        "partial gh body",
    ] {
        assert!(message.contains(wanted), "{message}");
    }
    assert!(!message.contains("no open bump"));
}

#[test]
fn empty_stdout_with_exit_zero_is_not_no_open_bump() {
    for body in ["", " \n\t"] {
        let mut lookup = Lookup::new();
        lookup.set("LOOKUP_RAW", body);
        let message = message(lookup.invoke(&json!([])));
        for wanted in ["gh pr list", "exited 0", "stderr:"] {
            assert!(message.contains(wanted), "{message}");
        }
        assert!(!message.contains("no open bump"));
        if body.is_empty() {
            assert!(message.contains("stdout was empty"), "{message}");
        } else {
            assert!(message.contains("stdout was whitespace"), "{message}");
            assert!(message.contains(r#"" \n\t""#), "{message}");
        }
    }
}

#[test]
fn non_json_stdout_fails_with_the_raw_output() {
    let raw = "not json { oops";
    let mut lookup = Lookup::new();
    lookup.set("LOOKUP_RAW", raw);
    assert!(message(lookup.invoke(&json!([]))).contains(raw));
}
