use phux_protocol::ids::{SessionId, SessionKey, WindowId};
use phux_protocol::wire::frame::{FrameKind, SessionLifetime};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};

use super::*;
use crate::testkit::{OrgFixture, ScriptSpec};

const NOTICE: &str = "satellite build-box is unreachable: link is down";

fn org_spec(fixture: OrgFixture) -> ScriptSpec {
    ScriptSpec::new().organization(fixture)
}

/// `phux kill --json` and `phux_kill` share one document; each keeps its own
/// `killed` (a member count or `true`), and both carry `members`.
#[test]
fn kill_documents_carry_both_surfaces_fields() {
    let cli = serde_json::json!(KillDocument::new("work", Some(3), Some(3)));
    assert_eq!(
        cli,
        serde_json::json!({
            "schema_version": 1, "target": "work", "killed": 3,
            "accepted": true, "end_observed": false, "members": 3,
        })
    );
    let tool = serde_json::json!(KillDocument::new("@2", true, None));
    assert_eq!(
        tool,
        serde_json::json!({
            "schema_version": 1, "target": "@2", "killed": true,
            "accepted": true, "end_observed": false,
        })
    );
}

mod tabs;
