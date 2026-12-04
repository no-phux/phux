//! The bump lookup across the actual subprocess and JSON boundary, without
//! contacting GitHub (was `scripts/test_release_open.py`). The fake `gh` is a
//! test fixture written per test.

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use anyhow::Result;
use serde_json::{Value, json};

use super::super::{BRANCH, Shell as _, System, Train};

const FAKE_GH: &str = r#"#!/bin/sh
: > "$LOOKUP_ARGS"
for arg in "$@"; do printf '%s\n' "$arg" >> "$LOOKUP_ARGS"; done
[ "$1 $2" = "pr list" ] || { echo "only the read-only lookup is permitted" >&2; exit 99; }
if [ -n "$LOOKUP_FAIL" ]; then
    echo 'gh: lookup refused' >&2
    printf '%s' "$LOOKUP_FAIL_STDOUT"
    exit 7
fi
if [ -n "${LOOKUP_RAW+set}" ]; then printf '%s' "$LOOKUP_RAW"; exit 0; fi
cat "$LOOKUP_RESPONSE"
echo
"#;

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
        let gh = root.join("gh");
        std::fs::write(&gh, FAKE_GH).unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let env = vec![
            (
                "PATH".to_owned(),
                format!("{}:/usr/bin:/bin", root.display()),
            ),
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
        self.assert_invoked_lookup();
        result
    }

    fn assert_invoked_lookup(&self) {
        let args = std::fs::read_to_string(self.root.join("arguments.txt")).unwrap();
        assert_eq!(
            args.lines().collect::<Vec<_>>(),
            [
                "pr",
                "list",
                "--base",
                "main",
                "--head",
                BRANCH,
                "--state",
                "open",
                "--json",
                "number,isDraft,headRefOid,isCrossRepository"
            ]
        );
    }

    fn lookup(&self, payload: &Value) -> Result<Option<Value>> {
        self.invoke(payload)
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
    assert_eq!(Lookup::new().lookup(&json!([])).unwrap(), None);
}

#[test]
fn same_repository_bump_is_preserved_including_opaque_extra_fields() {
    let mut own = pr(42, false);
    own["futureField"] = json!({ "opaque": "kept" });
    assert_eq!(
        Lookup::new().lookup(&json!([own.clone()])).unwrap(),
        Some(own)
    );
}

#[test]
fn matching_fork_is_not_armed_and_does_not_hide_own_bump() {
    let own = pr(43, false);
    assert_eq!(
        Lookup::new()
            .lookup(&json!([pr(42, true), own.clone()]))
            .unwrap(),
        Some(own)
    );
}

#[test]
fn only_matching_forks_means_no_own_bump() {
    assert_eq!(Lookup::new().lookup(&json!([pr(42, true)])).unwrap(), None);
}

#[test]
fn unexpected_container_fails_closed() {
    for payload in [Value::Null, json!({}), Value::from("unexpected")] {
        assert!(Lookup::new().lookup(&payload).is_err(), "{payload:?}");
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
            Lookup::new().lookup(&json!([record.clone()])).is_err(),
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
