use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExtSet};
use phux_protocol::ids::{ResourceKey, SessionKey};
use phux_protocol::wire::frame::{
    ArrangementDoc as WireDoc, ArrangementGroup, ArrangementNode, Command, EntryRef, EntryTarget,
    SessionLifetime,
};

use super::*;
use crate::testkit::{OrgFixture, serve_one};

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
