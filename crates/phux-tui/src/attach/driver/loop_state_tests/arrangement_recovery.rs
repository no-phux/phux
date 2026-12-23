/// phux-ytxc gap (c): a control connection that cannot open is a failed
/// arrangement read, reported, that releases the write fence; the attach
/// touches no layout metadata.
#[tokio::test(flavor = "current_thread")]
async fn an_unreachable_arrangement_link_is_a_failed_read_that_releases_the_fence() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mut client, mut server, mut out) =
        bootstrapped_loop_with(ServerFeatureSet::new()).await;
    let _ = frames_sent(&mut client, &mut server).await;
    state.set_control_dial(crate::attach::Dial::uds(&dir.path().join("absent.sock")));

    state.subscribe_bootstrap(&mut client, true).await.unwrap();
    assert!(
        state.arrangement.is_some(),
        "the link is set without connecting"
    );
    assert!(state.arrangement_read_owed);
    settle_read(&mut state, &mut client, &mut out).await;
    assert!(
        state.layout_read_complete,
        "the failed read releases the fence"
    );
    let sent = frames_sent(&mut client, &mut server).await;
    assert!(
        !sent.iter().any(|frame| matches!(
            frame,
            FrameKind::GetMetadata { scope: Scope::Group(_), .. }
                | FrameKind::SubscribeMetadata { scope: Scope::Group(_), .. }
                | FrameKind::SetMetadata { .. }
        )),
        "no layout metadata is read or written: {sent:?}"
    );
}

/// A failed first arrangement read is "not loaded", never "absent": nothing
/// is healed or written, and the read is retried before any write.
#[tokio::test(flavor = "current_thread")]
async fn a_failed_first_arrangement_read_never_overwrites_the_stored_record() {
    use phux_client::testkit::{OrgFixture, ScriptSpec, serve_one};
    use phux_protocol::wire::frame::{
        ArrangementDoc as WireDoc, ArrangementGroup, ArrangementNode, Command, EntryRef,
        EntryTarget, SessionLifetime,
    };
    let mut fixture = OrgFixture::new();
    let ours = fixture.session("test", SessionLifetime::Persistent);
    let shell = fixture.shell(ours);
    fixture.arrangement(
        ours,
        WireDoc {
            groups: vec![ArrangementGroup {
                locked: false,
                id: [7; 16],
                name: Some("build".to_owned()),
                tree: ArrangementNode::Leaf(EntryRef::new([1; 16], EntryTarget::Member(shell))),
            }],
        },
    );
    let our_id = fixture.live_session(&ours).unwrap();
    let dir = tempfile::tempdir().unwrap();

    let (mut state, mut client, mut server, mut out) =
        bootstrapped_loop_with(ServerFeatureSet::new()).await;
    let _ = frames_sent(&mut client, &mut server).await;
    // The dial names a socket that is not up yet.
    state.set_control_dial(crate::attach::Dial::uds(&dir.path().join("phux.sock")));
    state.peers.focused_session = Some(our_id);
    state.subscribe_bootstrap(&mut client, true).await.unwrap();
    // The peer reader dials the same socket; this test serves one link.
    state.peer_reader = None;
    settle_read(&mut state, &mut client, &mut out).await;
    assert!(state.layout_read_complete, "the fence is released");
    assert!(
        !state.arrangement.as_ref().unwrap().loaded(),
        "a failed read is not a loaded absent record"
    );
    assert!(
        !state.arrangement_read_owed,
        "a failed read does not spin; the next operation owes it again"
    );

    // The socket comes up; a local edit asks to write before any read.
    let spec = ScriptSpec::new()
        .server_features_ext(phux_protocol::ServerFeatureExtSet::with(&[
            phux_protocol::ServerFeatureExt::Organization,
        ]))
        .organization(fixture);
    let (_socket, org_server) = serve_one(dir.path(), spec);
    state.broadcast_layout().await;
    assert!(
        state.arrangement_read_owed,
        "an unsaved edit owes the read again"
    );
    settle_read(&mut state, &mut client, &mut out).await;
    assert!(
        state.arrangement.as_ref().unwrap().loaded(),
        "the retried read loads the record"
    );

    // Hang up the link and inspect what the server received.
    state.arrangement = None;
    let seen = tokio::time::timeout(Duration::from_secs(5), org_server)
        .await
        .expect("the server sees the hang-up")
        .unwrap();
    assert!(
        seen.iter().any(|frame| matches!(
            frame,
            FrameKind::Command {
                command: Command::ArrangementGet { .. },
                ..
            }
        )),
        "the record was read: {seen:?}"
    );
    assert!(
        !seen.iter().any(|frame| matches!(
            frame,
            FrameKind::Command {
                command: Command::ArrangementReplace { .. },
                ..
            }
        )),
        "the stored arrangement is never replaced: {seen:?}"
    );
}

/// An explicit empty record means every view is hidden, including after
/// a fresh attach has provisionally seeded a focused pane.
#[tokio::test(flavor = "current_thread")]
async fn an_empty_arrangement_keeps_the_bootstrap_pane_unarranged() {
    use phux_client::testkit::{OrgFixture, ScriptSpec, serve_one};
    use phux_protocol::wire::frame::{ArrangementDoc as WireDoc, Command, SessionLifetime};

    let mut org = OrgFixture::new();
    let session = org.session("test", SessionLifetime::Persistent);
    let shell = org.shell(session);
    org.arrangement(session, WireDoc { groups: Vec::new() });
    let session_id = org.live_session(&session).unwrap();
    let pane = org.live(&shell).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let spec = ScriptSpec::new().organization(org);
    let (socket, org_server) = serve_one(dir.path(), spec);

    let (mut state, mut client, _server, mut out) =
        bootstrapped_loop_with(ServerFeatureSet::new()).await;
    state.set_control_dial(crate::attach::Dial::uds(&socket));
    state.peers.focused_session = Some(session_id);
    state.mirror.workspace = ArrangementDoc::single(pane.clone());
    state.mirror.focused_resource = Some(pane.clone());
    state.mirror.members = HashSet::from([pane.clone()]);
    state.subscribe_bootstrap(&mut client, true).await.unwrap();
    settle_read(&mut state, &mut client, &mut out).await;

    assert!(state.layout_read_complete);
    assert!(state.mirror.workspace.groups.is_empty());
    assert!(state.mirror.focused_resource.is_none());
    assert_eq!(state.mirror.unarranged_members(), vec![pane]);
    state.arrangement = None;
    let commands = tokio::time::timeout(Duration::from_secs(5), org_server)
        .await
        .unwrap()
        .unwrap();
    assert!(commands.iter().any(|frame| matches!(
        frame,
        FrameKind::Command {
            command: Command::ArrangementGet { .. },
            ..
        }
    )));
    assert!(!commands.iter().any(|frame| matches!(
        frame,
        FrameKind::Command {
            command: Command::ArrangementReplace { .. },
            ..
        }
    )));
}

/// A client attached while its pane was ended reads the arrangement again
/// once that pane runs, as after `phux restore`: no arrangement changes then,
/// and only a read has the new handle. Another session's pane asks nothing.
#[tokio::test(flavor = "current_thread")]
async fn an_ended_pane_that_runs_again_owes_an_arrangement_read()
-> Result<(), Box<dyn std::error::Error>> {
    use phux_client::testkit::{OrgFixture, ScriptSpec, serve_one};
    use phux_protocol::ids::{ActivationId, ResourceKey};
    use phux_protocol::wire::frame::{
        AgentEvent, ArrangementDoc as WireDoc, ArrangementGroup, ArrangementNode, EntryRef,
        EntryTarget, ExecState, SessionLifetime,
    };

    let mut org = OrgFixture::new();
    let session = org.session("test", SessionLifetime::Persistent);
    let ended = org.ended_by_restart(session);
    org.arrangement(
        session,
        WireDoc {
            groups: vec![ArrangementGroup {
                locked: false,
                id: [7; 16],
                name: None,
                tree: ArrangementNode::Leaf(EntryRef::new([1; 16], EntryTarget::Member(ended))),
            }],
        },
    );
    let session_id = org.live_session(&session).ok_or("no session")?;
    let dir = tempfile::tempdir()?;
    let (socket, _org_server) = serve_one(dir.path(), ScriptSpec::new().organization(org));

    let (mut state, mut client, _server, mut out) =
        bootstrapped_loop_with(ServerFeatureSet::new()).await;
    state.set_control_dial(crate::attach::Dial::uds(&socket));
    state.peers.focused_session = Some(session_id);
    state.subscribe_bootstrap(&mut client, true).await?;
    settle_read(&mut state, &mut client, &mut out).await;
    assert!(!state.arrangement_unloaded(), "the first read worked");

    let elsewhere = ResourceKey::new([9; 16]).ok_or("zero key")?;
    for (resource, exec, owed) in [
        (elsewhere, ExecState::Running, false),
        (ended, ExecState::Starting, false),
        (ended, ExecState::Running, true),
    ] {
        state
            .apply_server_frame(
                &mut client,
                &mut out,
                None,
                FrameKind::Event {
                    terminal: None,
                    event: AgentEvent::ActivationChanged {
                        resource,
                        activation: ActivationId::new(2),
                        state: exec,
                        outcome: None,
                    },
                    stamp: None,
                },
                true,
                &mut RepaintAccumulator::default(),
            )
            .await?;
        assert_eq!(state.arrangement_read_owed, owed, "{resource} {exec:?}");
    }
    Ok(())
}
