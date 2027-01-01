use super::*;

fn keys(specs: &[&str]) -> Vec<String> {
    specs.iter().map(|s| (*s).to_owned()).collect()
}

fn record(name: &str, kind: Option<&str>) -> AgentRecord {
    AgentRecord {
        name: name.to_owned(),
        kind: kind.map(str::to_owned),
        ..AgentRecord::default()
    }
}

#[test]
fn key_specs_pass_or_refuse_the_whole_batch() {
    assert_eq!(
        phux_client::send_keys::check_keys(&keys(&["Enter", "C-c", "M-x", "yes please", "Up"])),
        Ok(())
    );
    let err = phux_client::send_keys::check_keys(&keys(&["approve", "Enter", "C-cc"]))
        .expect_err("`C-cc` must not be accepted as literal text");
    assert_eq!((err.index, err.spec.as_str()), (2, "C-cc"));
    for spec in ["C-", "M-", "c-esc2", "C-\u{e9}", "PageUpp", ""] {
        assert!(
            phux_client::send_keys::check_keys(&keys(&[spec])).is_err(),
            "'{spec}' must be refused rather than typed literally"
        );
    }
}

#[test]
fn names_and_kinds_compare_trimmed_and_case_insensitively() {
    assert_eq!(
        identity_mismatch(&record("reviewer", Some("claude")), None, None),
        None
    );
    let mismatch = identity_mismatch(&record("builder", Some("codex")), Some("reviewer"), None)
        .expect("a different name must be refused");
    assert!(
        mismatch.contains("builder") && mismatch.contains("reviewer"),
        "{mismatch}"
    );
    assert_eq!(
        identity_mismatch(
            &record("Reviewer", Some("Claude")),
            Some(" reviewer "),
            None
        ),
        None
    );
    assert_eq!(
        identity_mismatch(&record("reviewer", Some("claude")), None, Some("CLAUDE")),
        None
    );
    assert!(
        identity_mismatch(&record("reviewer", None), None, Some("claude")).is_some(),
        "a record with no kind cannot satisfy --expect-kind"
    );
    // A second OpenCode pane is `opencode-2`; `--expect-agent opencode` still holds.
    assert_eq!(
        identity_mismatch(
            &record("opencode-2", Some("opencode")),
            Some("opencode"),
            None
        ),
        None
    );
}
