//! `phux resource show`: one resource's inspection record (inventory entry,
//! process facet, tags, agent record), read on one connection without
//! attaching or subscribing.

use phux_core::process::TerminalProcessState;

/// `schema_version` of the `resource show --json` document.
pub const SHOW_SCHEMA_VERSION: u32 = 1;

/// The `process` object of a `GET_TERMINAL_STATE` document, or `None` when
/// it is absent (an older server) or unreadable.
pub(crate) fn parse_process(json: &str) -> Option<TerminalProcessState> {
    // Skip the per-cell grid instead of allocating it for every pane in `ls --process`.
    #[derive(serde::Deserialize)]
    struct Facet {
        process: TerminalProcessState,
    }
    // Serde also accepts structs encoded as arrays; the wire document is an object.
    if !json.trim_start().starts_with('{') {
        return None;
    }
    Some(serde_json::from_str::<Facet>(json).ok()?.process)
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn process_requires_an_object_and_a_complete_document() {
        for invalid in [
            r#"[{"cwd":"/wrong"}]"#,
            r#"{"process":{},"cells":["#,
            r#"{"process":null}"#,
        ] {
            assert!(parse_process(invalid).is_none());
        }
    }
}
