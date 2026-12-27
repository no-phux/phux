use phux_protocol::ids::{SessionId, SessionKey, WindowId};
use phux_protocol::wire::frame::{FrameKind, SessionLifetime};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};

use super::*;
use crate::kill::selection::session_is_empty;
use crate::testkit::{OrgFixture, ScriptSpec};

const NOTICE: &str = "satellite build-box is unreachable: link is down";

/// A per-id `KILL_RESOURCES` outcome is `Killed` only when no id failed,
/// and a refusal names each id that did.
#[test]
fn a_merged_kill_outcome_names_every_id_that_was_not_killed() {
    let json = |doc: &str| CommandResult::OkWith(CommandValue::Json(doc.to_owned()));
    let all = r#"{"schema_version":1,"killed":["@1","devbox/@2"],"not_found":[],"failed":[]}"#;
    assert_eq!(KillOutcome::from_result(json(all)), KillOutcome::Killed);
    let partial = r#"{"schema_version":1,"killed":["@1"],"not_found":[],
            "failed":[{"id":"devbox/@2","code":107,"message":"link is down"}]}"#;
    assert_eq!(
        KillOutcome::from_result(json(partial)),
        KillOutcome::Partial(serde_json::from_str(partial).expect("partial document"))
    );
    assert!(matches!(
        KillOutcome::from_result(json("x")),
        KillOutcome::Unexpected(_)
    ));
}

/// The kill verbs send their frames, and an interleaved degradation
/// notice reaches the caller beside the outcome.
#[tokio::test]
async fn kill_verbs_send_the_expected_frames_and_keep_degradation() {
    let (_dir, mut conn, server) =
        crate::testkit::connect_one(ScriptSpec::new().degradation_notice(NOTICE)).await;
    let ids = vec![ResourceId::local(1), ResourceId::local(2)];
    let (outcome, degradation) = kill_resources(&mut conn, 1, ids.clone())
        .await
        .expect("scripted server");
    assert_eq!(outcome, KillOutcome::Killed);
    assert_eq!(degradation.notices(), [NOTICE.to_owned()]);
    let (outcome, _) = kill_resource(&mut conn, 2, ResourceId::local(3))
        .await
        .expect("scripted server");
    assert_eq!(outcome, KillOutcome::Killed);
    drop(conn);
    let seen = server.await.expect("scripted server task");

    assert!(seen.iter().any(|frame| matches!(
        frame,
        FrameKind::Command { command: Command::KillResources { ids: seen_ids, .. }, .. }
            if *seen_ids == ids
    )));
    assert!(killed_one(&seen, 3), "sent {seen:?}");
}

/// A keyed kill carries its key.
#[tokio::test]
async fn a_keyed_kill_carries_its_key() {
    let (_dir, mut conn, server) = crate::testkit::connect_one(ScriptSpec::new()).await;
    let key = IdempotencyKey::new([7; 16]).expect("non-zero");
    kill_resource_keyed(&mut conn, 1, ResourceId::local(3), key)
        .await
        .expect("scripted server");
    drop(conn);
    let seen = server.await.expect("scripted server task");
    assert!(seen.iter().any(|frame| matches!(
        frame,
        FrameKind::Command {
            command: Command::KillResource {
                operation_id: Some(_),
                ..
            },
            ..
        }
    )));
}

fn killed_one(seen: &[FrameKind], id: u32) -> bool {
    seen.iter().any(|frame| {
        matches!(
            frame,
            FrameKind::Command { command: Command::KillResource { terminal_id, .. }, .. }
                if *terminal_id == ResourceId::local(id)
        )
    })
}

fn org_spec(fixture: OrgFixture) -> ScriptSpec {
    ScriptSpec::new().organization(fixture)
}

/// Emptiness comes from the session facet when the server reports it,
/// never from the synthesized window count.
#[test]
fn emptiness_reads_the_session_facet() {
    let (busy, parked, agent) = (SessionId::new(1), SessionId::new(2), SessionId::new(3));
    let state = SessionSnapshot::new(busy, WindowId::new(10), ResourceId::local(1))
        .with_sessions(vec![
            SessionInfo::new(busy, "busy").with_window_count(0),
            SessionInfo::new(parked, "parked").with_window_count(1),
            SessionInfo::new(agent, "agent").with_window_count(1),
        ])
        .with_resources(vec![
            ResourceInfo::new(ResourceId::local(1), WindowId::new(99), 80, 24)
                .with_session(Some(busy)),
            ResourceInfo::new(ResourceId::local(2), WindowId::new(99), 0, 0)
                .with_kind(phux_protocol::ids::ResourceKind::AgentSession)
                .with_session(Some(agent)),
        ]);
    assert!(!session_is_empty(&state, "busy"));
    assert!(session_is_empty(&state, "parked"));
    assert!(session_is_empty(&state, "agent"), "no Terminal");
}

#[tokio::test]
async fn lost_close_replies_never_become_success_and_keep_the_original_identity() {
    use crate::testkit::ScriptedServer;
    use tokio::net::UnixListener;
    for mode in 0..4 {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("drop.sock");
        let listener = UnixListener::bind(&socket).expect("bind");
        let server = tokio::spawn(async move {
            ScriptedServer::accept_then_drop_reply(&listener, ScriptSpec::new()).await
        });
        let mut conn = Connection::connect(&socket).await.expect("connect");
        let key = IdempotencyKey::new([19; 16]).expect("key");
        let result = match mode {
            0 => {
                kill_session(
                    &mut conn,
                    SessionKey::new([17; 16]).expect("session"),
                    "work",
                )
                .await
            }
            1 => super::session::kill_keyed(&mut conn, "@1", vec![ResourceId::local(1)], key).await,
            2 => {
                super::session::kill_whole_session(
                    &mut conn,
                    "work",
                    vec![ResourceId::local(1), ResourceId::local(2)],
                    Some(key),
                )
                .await
            }
            _ => {
                super::session::kill_each_terminal(
                    &mut conn,
                    vec![ResourceId::local(1), ResourceId::local(2)],
                    "#all",
                )
                .await
            }
        };
        let error = result.expect_err("EOF cannot confirm destruction");
        let document = error.outcome_document().expect("typed outcome");
        assert_eq!(document["error"]["code"], "outcome_unknown");
        assert_eq!(document["error"]["recovery"]["effect_certainty"], "unknown");
        assert_eq!(document["error"]["recovery"]["next_action"], "reconcile");
        if mode == 3 {
            assert_eq!(document["error"]["target"], "#all");
            assert_eq!(
                document["error"]["results"]["not_sent"],
                serde_json::json!(["@2"])
            );
            assert_eq!(
                document["error"]["results"]["accepted"],
                serde_json::json!([])
            );
        }
        drop(conn);
        let frames = server.await.expect("server");
        let command = frames
            .iter()
            .find_map(|frame| match frame {
                FrameKind::Command { command, .. } => Some(command),
                _ => None,
            })
            .expect("one close command");
        let original = match command {
            Command::SessionKill { operation, .. } => Some(operation.to_hex()),
            Command::KillResource { operation_id, .. }
            | Command::KillResources { operation_id, .. } => {
                operation_id.map(phux_protocol::IdempotencyKey::to_hex)
            }
            other => panic!("unexpected command {other:?}"),
        };
        assert_eq!(
            document["error"]["recovery"]["operation_id"].as_str(),
            original.as_deref()
        );
        assert_eq!(
            frames
                .iter()
                .filter(|frame| matches!(frame, FrameKind::Command { .. }))
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn keyed_session_close_uses_the_callers_operation_without_reminting() {
    let mut fixture = OrgFixture::new();
    fixture.session("work", SessionLifetime::Persistent);
    let (_dir, mut conn, server) = crate::testkit::connect_one(org_spec(fixture)).await;
    let operation = IdempotencyKey::new([23; 16]).expect("operation");
    let selector = crate::selector::parse("work").expect("selector");
    let done = selected(
        &mut conn,
        &selector,
        "work",
        Some(operation),
        &mut Vec::new(),
    )
    .await
    .expect("close accepted");
    assert_eq!(
        done.recovery.expect("operation").operation_id,
        Some(operation.to_hex())
    );
    drop(conn);
    let seen = server.await.expect("server");
    assert!(seen.iter().any(|frame| matches!(
        frame, FrameKind::Command { command: Command::SessionKill { operation: actual, .. }, .. }
            if *actual == operation
    )));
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
