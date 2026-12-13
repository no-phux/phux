//! `when_quiet` on the input tools: a send held while someone types ends
//! with the CLI's `--when-quiet` documents.

use phux_client::testkit::ScriptSpec;
use phux_protocol::caps::ServerFeatureExt2Set;
use phux_protocol::wire::frame::{CommandResult, ErrorCode};
use serde_json::{Value, json};

use super::{dispatch_against, state};

/// A pane someone keeps typing into: every quiet-gated send is refused.
fn typing() -> ScriptSpec {
    ScriptSpec::new()
        .state(state())
        .apply_result(CommandResult::Error {
            code: ErrorCode::PreconditionFailed,
            message: "someone is typing".to_owned(),
        })
}

fn calls() -> [(&'static str, Value); 2] {
    [
        (
            "phux_send_keys",
            json!({ "target": "@1", "keys": ["ship it", "Enter"], "when_quiet": 1, "timeout": 0.3 }),
        ),
        (
            "phux_paste",
            json!({ "target": "@1", "text": "ship it", "when_quiet": 1, "timeout": 0.3 }),
        ),
    ]
}

/// Typing that outlasts `timeout` is `send-keys --when-quiet`'s exit-124
/// `timed_out` document, nothing sent; a quiet pane takes the send whole.
#[tokio::test]
async fn a_quiet_send_times_out_as_the_cli_does_while_someone_types() {
    for (tool, args) in calls() {
        let err = dispatch_against(tool, args.clone(), typing)
            .await
            .expect_err("never quiet");
        let document = err.document();
        assert_eq!(document["error"]["code"], "timed_out", "{tool}: {document}");
        assert_eq!(document["exit_code"], 124, "{tool}: {document}");
        assert!(
            document["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("nothing was sent to it")),
            "{tool}: {document}"
        );

        let sent = dispatch_against(tool, args, || ScriptSpec::new().state(state())).await;
        assert!(
            sent.as_ref().is_ok_and(|sent| sent["sent"] == true),
            "a quiet pane takes it: {tool}: {sent:?}"
        );
    }
}

/// A server without `QUIET_INPUT` would write at once, so nothing is sent:
/// `server_too_old`, exit 2.
#[tokio::test]
async fn a_quiet_send_refuses_a_server_that_cannot_hold_it() {
    let old = || {
        ScriptSpec::new()
            .state(state())
            .server_features_ext2(ServerFeatureExt2Set::new())
    };
    for (tool, args) in calls() {
        let err = dispatch_against(tool, args, old)
            .await
            .expect_err("old server");
        let document = err.document();
        assert_eq!(
            document["error"]["code"], "server_too_old",
            "{tool}: {document}"
        );
        assert_eq!(document["exit_code"], 2, "{tool}: {document}");
    }
}

/// `timeout` alone, or a duration out of range, is refused before anything
/// is resolved or sent.
#[tokio::test]
async fn quiet_arguments_are_checked_before_sending() {
    for (tool, mut args) in calls() {
        for (key, value) in [
            ("when_quiet", Value::Null),
            ("when_quiet", json!(0)),
            ("timeout", json!(-1)),
        ] {
            let mut bad = args.clone();
            if let Some(object) = bad.as_object_mut() {
                if value.is_null() {
                    object.remove(key);
                } else {
                    object.insert(key.to_owned(), value);
                }
            }
            let err = dispatch_against(tool, bad, typing)
                .await
                .expect_err("bad arguments");
            assert!(err.0.contains('`'), "{tool}: {}", err.0);
        }
        args["timeout"] = json!(5000);
        assert!(
            dispatch_against(tool, args, typing).await.is_err(),
            "{tool}"
        );
    }
}
