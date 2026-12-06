//! Real control redial keeps durable keys/handles while proving a new HELLO owner.
use super::*;
use phux_client::testkit::{OrgFixture, ScriptSpec, serve_one};
use phux_protocol::wire::frame::{
    ArrangementDoc as WireDoc, ArrangementGroup, ArrangementNode, EntryRef, EntryTarget,
    SplitDirection,
};

fn fixture() -> (OrgFixture, SessionId) {
    let mut fixture = OrgFixture::new();
    let work = fixture.session(
        "work",
        phux_protocol::wire::frame::SessionLifetime::Persistent,
    );
    let a = fixture.shell(work);
    let b = fixture.shell(work);
    fixture.arrangement(
        work,
        WireDoc {
            groups: vec![ArrangementGroup::new(
                [7; 16],
                Some("same group".into()),
                ArrangementNode::Split {
                    dir: SplitDirection::Horizontal,
                    ratio: 0.5,
                    first: Box::new(ArrangementNode::Leaf(EntryRef::new(
                        [1; 16],
                        EntryTarget::Member(a),
                    ))),
                    second: Box::new(ArrangementNode::Leaf(EntryRef::new(
                        [2; 16],
                        EntryTarget::Member(b),
                    ))),
                },
            )],
        },
    );
    let live = fixture.live_session(&work).unwrap();
    (fixture, live)
}

fn private_rig(canonical: &ArrangementDoc, session: SessionId) -> LoopRig {
    let mut rig = LoopRig::plain();
    rig.state.peers.focused_session = Some(session);
    rig.state.layout_read_complete = true;
    rig.state.mirror.workspace = canonical.clone();
    let panes = crate::layout::leaves(canonical.groups[0].state.tree.as_ref().unwrap());
    publish_panes(
        &mut rig.state,
        &[(&panes[0], 39, 24, b""), (&panes[1], 39, 24, b"")],
    );
    let candidate = crate::layout::set_ratio_at(
        canonical.groups[0].state.tree.as_ref().unwrap(),
        &crate::layout::NodePath::root(),
        0.75,
    )
    .unwrap();
    rig.state
        .mirror
        .geometry
        .record(canonical, canonical.groups[0].id, &candidate)
        .unwrap();
    rig
}

#[tokio::test(flavor = "current_thread")]
async fn control_redial_proven_incarnation_resets_before_adopt_not_on_failed_read() {
    let (fixture, session) = fixture();
    let main_dir = tempfile::tempdir().unwrap();
    let control_dir = tempfile::tempdir().unwrap();
    let (main_socket, main_server) = serve_one(
        main_dir.path(),
        ScriptSpec::new()
            .server_id(b"S1".to_vec())
            .organization(fixture.clone()),
    );
    let mut main = Connection::connect(&main_socket).await.unwrap();
    let (socket, first_server) = serve_one(
        control_dir.path(),
        ScriptSpec::new()
            .server_id(b"S1".to_vec())
            .organization(fixture.clone()),
    );
    let mut link = crate::attach::arrangement_link::ArrangementLink::lazy(
        crate::attach::Dial::uds(&socket),
        session,
    );
    let canonical = link.read().await.unwrap().unwrap();
    assert!(link.take_geometry_reset());
    let mut rig = private_rig(&canonical, session);
    let private = rig.state.mirror.geometry.project(&canonical).into_owned();
    assert_ne!(private, canonical);
    // Abruptly stop ONLY our scripted control task: the next real read
    // observes transport loss and exercises ArrangementLink::settle/redial.
    first_server.abort();
    assert!(first_server.await.unwrap_err().is_cancelled());
    std::fs::remove_file(&socket).unwrap(); // Only this test's closed disposable socket.
    rig.state.arrangement = Some(link);
    rig.state.arrangement_read_owed = true;
    rig.state
        .settle_arrangement_read(
            &mut main,
            &mut rig.out,
            None,
            &mut RepaintAccumulator::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        rig.state.mirror.geometry.project(&canonical).as_ref(),
        &private,
        "unproven failed read preserves original geometry"
    );
    let (replacement, second_server) = serve_one(
        control_dir.path(),
        ScriptSpec::new()
            .server_id(b"S2".to_vec())
            .organization(fixture),
    );
    assert_eq!(replacement, socket);
    rig.state.arrangement_read_owed = true;
    rig.state
        .settle_arrangement_read(
            &mut main,
            &mut rig.out,
            None,
            &mut RepaintAccumulator::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        main.server_id(),
        Some(b"S1".as_slice()),
        "main has not received a replacement Attached"
    );
    assert_eq!(
        rig.state.mirror.workspace.groups[0].state.tree, canonical.groups[0].state.tree,
        "durable key/group/handles/tree really were restored"
    );
    assert!(
        matches!(
            rig.state
                .mirror
                .geometry
                .project(&rig.state.mirror.workspace),
            std::borrow::Cow::Borrowed(_)
        ),
        "proven S2 owner has no S1 override before paint/adoption continuation"
    );
    assert!(
        rig.state
            .arrangement
            .as_ref()
            .unwrap()
            .action_placement(&main)
            .is_none(),
        "never join new control authority to the old main caller"
    );
    drop(rig);
    drop(main);
    tokio::time::timeout(std::time::Duration::from_secs(3), second_server)
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), main_server)
        .await
        .unwrap()
        .unwrap();
}
