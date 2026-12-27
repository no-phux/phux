use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExtSet};
use phux_protocol::ids::{ResourceKey, SessionKey};
use phux_protocol::wire::frame::{
    ArrangementDoc as WireDoc, ArrangementGroup, ArrangementNode, Command, EntryRef, EntryTarget,
    SessionLifetime,
};

use super::*;
use crate::testkit::{OrgFixture, serve_one};

fn member(key: ResourceKey, n: u8) -> ArrangementNode {
    ArrangementNode::Leaf(EntryRef::new([n; 16], EntryTarget::Member(key)))
}

/// A session with two shells, `a` arranged alone in one group.
fn arranged() -> (OrgFixture, SessionKey, ResourceKey, ResourceKey) {
    let mut fixture = OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    let a = fixture.shell(work);
    let b = fixture.shell(work);
    fixture.arrangement(
        work,
        WireDoc {
            groups: vec![ArrangementGroup {
                locked: false,
                id: [7; 16],
                name: Some("main".to_owned()),
                tree: member(a, 1),
            }],
        },
    );
    (fixture, work, a, b)
}

async fn connect(
    fixture: OrgFixture,
) -> (
    Connection,
    tokio::task::JoinHandle<Vec<FrameKind>>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let spec = ScriptSpec::new()
        .server_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]))
        .organization(fixture);
    let (socket, server) = serve_one(dir.path(), spec);
    (Connection::connect(&socket).await.unwrap(), server, dir)
}

fn replaces(seen: &[FrameKind]) -> Vec<WireDoc> {
    seen.iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::ArrangementReplace { document, .. },
                ..
            } => Some(document.clone()),
            _ => None,
        })
        .collect()
}

/// A session the server lists without an arrangement reads as missing,
/// with no write through the legacy key.
#[tokio::test]
async fn a_missing_arrangement_is_an_error_not_a_legacy_write() {
    let mut fixture = OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    fixture.shell(work);
    let session = fixture.live_session(&work).unwrap();
    let (mut conn, server, _dir) = connect(fixture).await;
    let err = LayoutOps::new(&mut conn, session, 10)
        .read()
        .await
        .unwrap_err();
    assert!(matches!(err, LayoutOpsError::MissingLayout), "{err:?}");
    drop(conn);
    let seen = server.await.unwrap();
    assert!(
        !seen
            .iter()
            .any(|frame| matches!(frame, FrameKind::SetMetadata { .. })),
        "no legacy metadata write: {seen:?}"
    );
}
