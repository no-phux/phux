use super::*;
use crate::attach::connection::Connection;
use crate::testkit::ScriptSpec;
use phux_protocol::ids::IdempotencyKey;
use phux_protocol::wire::frame::{Command, FrameKind, SessionLifetime};
use std::collections::BTreeMap;

mod create_receipts;

fn scripted(
    spec: ScriptSpec,
) -> (
    std::path::PathBuf,
    tempfile::TempDir,
    tokio::task::JoinHandle<Vec<FrameKind>>,
) {
    let dir = tempfile::tempdir().expect("temp dir");
    let (socket, server) = crate::testkit::serve_one(dir.path(), spec);
    (socket, dir, server)
}

fn work_request(env: &BTreeMap<String, String>) -> CreateSessionRequest<'_> {
    CreateSessionRequest {
        idempotency_key: None,
        name: "work",
        command: None,
        cwd: None,
        env,
        agent_session: None,
        lifetime: SessionLifetime::Persistent,
        attrs: &[],
    }
}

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
