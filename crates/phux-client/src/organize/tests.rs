use super::*;
use crate::testkit::{OrgFixture, ScriptSpec};
use phux_client_core::organize::{JudgeKind, PlannedRename};
use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExtSet};
use phux_protocol::wire::frame::{ExecState, SessionLifetime};

fn org_spec(fixture: OrgFixture) -> ScriptSpec {
    ScriptSpec::new()
        .server_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]))
        .organization(fixture)
}

/// A terminal moved by someone else after planning is skipped, not
/// moved back over their edit, and not journaled.
#[tokio::test]
async fn apply_skips_terminals_moved_since_the_plan() {
    let mut fixture = OrgFixture::new();
    let planned_from = fixture.session("misc", SessionLifetime::Persistent);
    let now_in = fixture.session("elsewhere", SessionLifetime::Persistent);
    let target = fixture.session("phux", SessionLifetime::Persistent);
    let pane = fixture.resource(now_in, Some(ExecState::Running));
    let (_dir, mut conn, server) = crate::testkit::connect_one(org_spec(fixture)).await;
    let plan = Plan {
        judge: JudgeKind::Jev,
        creates: Vec::new(),
        moves: vec![planner::PlannedMove {
            pane,
            label: "@1".into(),
            from: planned_from,
            from_name: "misc".into(),
            to: Some(target),
            to_name: "phux".into(),
            confidence: 0.9,
        }],
        renames: Vec::new(),
        kept: Vec::new(),
    };
    let applied = apply(&mut conn, &plan).await;
    assert!(applied.failures.is_empty(), "{:?}", applied.failures);
    assert_eq!(applied.skipped.len(), 1);
    assert!(applied.journal.moved.is_empty());
    let after = org::fetch(&mut conn, OrgFilter::All, 1)
        .await
        .expect("fetch");
    assert_eq!(after.resource(&pane).map(|r| r.session), Some(now_in));
    drop(conn);
    server.await.expect("scripted server");
}

/// A plan's creates, moves, and renames ride the typed commands, and
/// undo reverses them: members return, renames revert, and the created
/// session is deleted.
#[tokio::test]
async fn apply_then_undo_round_trips() {
    let mut fixture = OrgFixture::new();
    let home = fixture.session("misc", SessionLifetime::Persistent);
    let pane = fixture.resource(home, Some(ExecState::Running));
    let (_dir, mut conn, server) = crate::testkit::connect_one(org_spec(fixture)).await;
    let plan = Plan {
        judge: JudgeKind::Heuristic,
        creates: vec![planner::NewSession {
            name: "phux".into(),
            project_id: "github.com/no-phux/phux".into(),
            project_name: "phux".into(),
            checkout: "/src/phux".into(),
        }],
        moves: vec![planner::PlannedMove {
            pane,
            label: "@1".into(),
            from: home,
            from_name: "misc".into(),
            to: None,
            to_name: "phux".into(),
            confidence: 1.0,
        }],
        renames: vec![PlannedRename {
            session: home,
            from: "misc".into(),
            to: "tidy".into(),
        }],
        kept: Vec::new(),
    };
    let applied = apply(&mut conn, &plan).await;
    assert!(applied.failures.is_empty(), "{:?}", applied.failures);
    assert_eq!(applied.journal.created.len(), 1);
    assert_eq!(applied.journal.moved.len(), 1);
    assert_eq!(applied.journal.renamed.len(), 1);
    let after = org::fetch(&mut conn, OrgFilter::All, 1)
        .await
        .expect("fetch");
    let created = applied.journal.created[0].key;
    assert_eq!(after.resource(&pane).map(|r| r.session), Some(created));
    assert_eq!(after.session(&home).map(|s| s.name.as_str()), Some("tidy"));

    let undone = undo(&mut conn, &applied.journal).await.expect("undo");
    assert!(undone.failures.is_empty(), "{:?}", undone.failures);
    let after = org::fetch(&mut conn, OrgFilter::All, 1)
        .await
        .expect("fetch");
    assert_eq!(after.resource(&pane).map(|r| r.session), Some(home));
    assert_eq!(after.session(&home).map(|s| s.name.as_str()), Some("misc"));
    assert!(after.session(&created).is_none());
    drop(conn);
    server.await.expect("scripted server");
}

/// Another server's journal is refused before anything is sent, and
/// a step keeps its code in the `--json` documents.
#[tokio::test]
async fn undo_refuses_another_servers_journal() {
    let mut fixture = OrgFixture::new();
    fixture.session("misc", SessionLifetime::Persistent);
    let (_dir, mut conn, server) = crate::testkit::connect_one(org_spec(fixture)).await;
    let mut journal = Journal::new();
    journal.authority = Some(AuthorityId::new([0xee; 16]).expect("non-zero"));
    let refused = undo(&mut conn, &journal).await;
    assert!(
        matches!(refused, Err(OrganizeError::OtherServer)),
        "{refused:?}"
    );
    drop(conn);
    server.await.expect("scripted server");

    let report = Report {
        journal: Journal::new(),
        failures: vec![Step {
            step: "delete web".into(),
            code: "not_empty",
            message: "it holds work".into(),
        }],
        skipped: Vec::new(),
    };
    let document = undo_document(&report);
    assert_eq!(document["failures"][0]["code"], "not_empty");
    assert_eq!(document["failures"][0]["step"], "delete web");
}
