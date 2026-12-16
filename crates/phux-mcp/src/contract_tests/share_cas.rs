use phux_client::testkit::ScriptSpec;
use phux_protocol::share::{MAX_SHARE_DATA, ShareAnswer, ShareCode, ShareRequest};
use serde_json::json;

use super::{call_share, validate_output};

fn cas_server() -> ScriptSpec {
    ScriptSpec::new().share_responder(|name, request| {
        assert_eq!(name, "notes");
        let (base_rev, answer) = match request {
            ShareRequest::Write {
                path,
                if_absent,
                base_rev,
                offset,
                data,
                end,
                ..
            } => {
                assert_eq!(path, "note");
                assert!(!if_absent);
                assert_eq!(*end, base_rev.is_some());
                (
                    *base_rev,
                    ShareAnswer::Write {
                        rev: 5,
                        sha256: "after".into(),
                        size: offset + data.len() as u64,
                        seq: 8,
                        staged: !end,
                    },
                )
            }
            ShareRequest::Edit {
                path,
                old,
                new,
                base_rev,
            } => {
                assert_eq!(path, "note");
                assert_eq!(old, b"ab");
                assert_eq!(new, b"AB");
                assert!(base_rev.is_some());
                (
                    *base_rev,
                    ShareAnswer::Edited {
                        path: path.clone(),
                        rev: 5,
                        sha256: "after".into(),
                        size: 6,
                        seq: 8,
                    },
                )
            }
            _ => panic!("expected a conditional mutation, got {request:?}"),
        };
        let answer = match base_rev {
            Some(4) | None => answer,
            Some(_) => ShareAnswer::Error {
                code: ShareCode::StaleRevision,
                current_rev: Some(4),
                current_sha: Some("before".into()),
                detail: None,
            },
        };
        serde_json::to_string(&answer).expect("share answer")
    })
}

#[tokio::test]
async fn share_mutations_forward_the_revision_and_report_server_conflicts() {
    for (tool, mut args) in [
        ("phux_share_write", json!({"text": "next"})),
        ("phux_share_edit", json!({"old": "ab", "new": "AB"})),
    ] {
        args["name"] = json!("notes");
        args["path"] = json!("note");
        args["base_rev"] = json!(1);
        let error = call_share(tool, args.clone(), cas_server)
            .await
            .expect_err(tool);
        let document = error.document();
        assert_eq!(document["error"]["code"], "stale_revision");
        assert_eq!(document["error"]["current_rev"], 4);
        assert_eq!(document["error"]["current_sha"], "before");

        args["base_rev"] = json!(4);
        let result = call_share(tool, args, cas_server).await.expect(tool);
        validate_output(tool, &result);
        assert_eq!(result["rev"], 5);
        assert_eq!(result["sha256"], "after");
    }
}

#[tokio::test]
async fn multipart_share_write_checks_the_revision_on_publish()
-> Result<(), crate::tools::ToolError> {
    let mut args = json!({
        "name": "notes", "path": "note", "base_rev": 1,
        "text": "x".repeat(MAX_SHARE_DATA + 1),
    });
    let error = call_share("phux_share_write", args.clone(), cas_server)
        .await
        .expect_err("stale final chunk");
    assert_eq!(error.document()["error"]["code"], "stale_revision");
    args["base_rev"] = json!(4);
    let result = call_share("phux_share_write", args, cas_server).await?;
    assert_eq!(result["size"], MAX_SHARE_DATA + 1);
    assert_eq!(result["staged"], false);
    Ok(())
}
