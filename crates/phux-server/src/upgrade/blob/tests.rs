use std::fs::File;
use std::io::{Seek as _, Write as _};

use super::*;

/// One that has `bytes`, at its start.
pub(super) fn file(bytes: &[u8]) -> File {
    let mut file = tempfile::tempfile().expect("a file");
    file.write_all(bytes).expect("write");
    file.rewind().expect("rewind");
    file
}

#[test]
fn rejects_unknown_version() {
    let json = format!(
        r#"{{"version": {}, "listener_fd": 3, "counters": {{"next_session_wire_id": 1,
        "next_terminal_wire_id": 1, "next_window_wire_id": 1, "next_touch_timestamp": 1}},
        "sessions": [], "windows": [], "panes": []}}"#,
        BLOB_VERSION + 1
    );
    match StateBlob::from_bytes(json.as_bytes()) {
        Err(BlobError::Version { found, expected }) => {
            assert_eq!(found, BLOB_VERSION + 1);
            assert_eq!(expected, BLOB_VERSION);
        }
        other => panic!("expected version error, got {other:?}"),
    }
}

/// An image that predates the organization records writes no `org`; its
/// handoff is refused before the re-exec instead of imported.
#[test]
fn a_blob_without_records_is_refused() {
    let json = r#"{"version": 1, "listener_fd": 3, "counters": {"next_session_wire_id": 1,
        "next_terminal_wire_id": 1, "next_window_wire_id": 1, "next_touch_timestamp": 1},
        "sessions": [], "windows": [], "panes": []}"#;
    let reason =
        preflight(file(json.as_bytes()), &phux_terminal::TerminalEngine).expect_err("no records");
    assert!(reason.contains("missing field `org`"), "{reason}");
}
