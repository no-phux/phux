
use super::*;

/// A layout the server would not hand over says nothing about the tab: the
/// verb reports the read, not a missing target.
#[tokio::test]
async fn an_unread_layout_is_not_a_missing_target() -> Result<(), Box<dyn std::error::Error>> {
    use phux_client::testkit::{OrgFixture, ScriptSpec, serve_one};
    use phux_protocol::wire::frame::{ArrangementDoc, Refusal as Refused, SessionLifetime};

    let mut fixture = OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    fixture.shell(work);
    fixture.arrangement(work, ArrangementDoc::default());
    let fixture = fixture.refuse_next("arrangement_get", Refused::ExecutionUncertain);
    let inventory = fixture.inventory();
    let dir = tempfile::tempdir()?;
    let (socket, _server) = serve_one(dir.path(), ScriptSpec::new().organization(fixture));
    let mut conn = Connection::connect(&socket).await?;
    let refusal = resolve(&mut conn, &inventory, "work:0", "relaunch").await;
    let refusal = refusal.err().ok_or("resolved without a layout")?;
    assert_eq!((refusal.err.code, refusal.exit), (codes::PARTIAL_VIEW, 3));
    assert!(refusal.err.message.contains("could not read the layout"));
    Ok(())
}
