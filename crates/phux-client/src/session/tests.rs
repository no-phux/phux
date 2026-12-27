use super::*;

/// `phux rename --json` and `phux_rename` print this one document: the
/// CLI's `session` and `renamed_from`, and the tool's `renamed`.
#[test]
fn rename_document_carries_both_surfaces_fields() {
    assert_eq!(
        rename_document("work", "play"),
        serde_json::json!({
            "schema_version": 1,
            "session": "play",
            "renamed_from": "work",
            "renamed": { "from": "work", "to": "play" },
        })
    );
}
