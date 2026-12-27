use super::super::*;
use super::support::*;
use crate::runtime::upgrade::kinds::agent_session::request_agent_session_cut;
use phux_agent_session::session::AgentSessionResource as _;

#[tokio::test(flavor = "current_thread")]
async fn actual_exec_failure_resumes_the_next_append_without_a_barrier() {
    crate::runtime::test_support::local(async {
        let state = SharedState::new();
        let (_, _, append) = state.with_mut(old_image_with_agent_sessions);
        append_records(&append, "{\"type\":\"prompt\"}").await;
        let (_, seal) = capture_blob(&state).await;
        assert!(matches!(
            try_append(&append, "{\"type\":\"stop\"}").await,
            Err(phux_agent_session::session::AppendRejection::Overflow(_))
        ));
        let (plan, _listener, _) = unexecutable_plan(&state, seal);
        assert_eq!(
            plan.exec(&state).await.kind(),
            std::io::ErrorKind::PermissionDenied
        );
        let next = append_records(&append, "{\"type\":\"stop\"}").await;
        assert_eq!(next.first_seq, 2, "failed appends consumed no sequence");
    })
    .await;
}

/// The acknowledgement yields, so the tree can move between the staged blob
/// and the exec. What ended leaves the blob, what was written is carried, and
/// a pane that no cut covers calls the exec off.
#[tokio::test(flavor = "current_thread")]
async fn the_exec_carries_the_tree_as_it_is_and_never_drops_a_new_pane() {
    crate::runtime::test_support::local(async {
        let state = SharedState::new();
        let _ = state.with_mut(old_image_with_agent_sessions);
        let (_, seal) = capture_blob(&state).await;
        let (mut plan, _listener, _) = unexecutable_plan(&state, seal);
        let before = plan.staged.blob.panes.len();
        assert!(before > 0);

        let key = "test.written-late/v1";
        state.with_mut(|s| {
            let pane = &plan.staged.blob.panes[0];
            let wire = phux_protocol::ids::ResourceId::local(pane.wire_id);
            if let Some(core) = s.idspace.resource_from_wire(&wire) {
                let _ = s.reap_resource(core);
            }
            let global = phux_protocol::wire::frame::Scope::Global;
            let _ = s.metadata_set(&global, key, b"late".to_vec());
        });
        assert!(plan.restage(&state).is_ok());
        assert_eq!(plan.staged.blob.panes.len(), before - 1);
        let mut bytes = Vec::new();
        assert!(std::io::Read::read_to_end(&mut plan.staged.file, &mut bytes).is_ok());
        let Ok(written) = StateBlob::from_bytes(&bytes) else {
            panic!("the staged file is a blob");
        };
        assert_eq!(written.panes.len(), before - 1, "the file was staged again");
        assert!(written.metadata.iter().any(|entry| entry.key == key));

        state
            .with_mut(|s| {
                let (_, pane) = s.seed_session("late");
                let live = crate::runtime::apps::terminal::test_support::blank_terminal(80, 24);
                s.register_resource_handle(pane, live.handle, live.token)
            })
            .unwrap();
        let error = plan.exec(&state).await.to_string();
        assert!(error.contains("retry the upgrade"), "{error}");
        let gate = state.with(|s| s.upgrade_gate().clone());
        let waited = tokio::time::timeout(Duration::from_secs(5), gate.passed()).await;
        assert!(waited.is_ok(), "a called-off upgrade lets clients through");
    })
    .await;
}

/// Undoing the close of a session changes no record, so only the closes show
/// it. Handed over all the same, the new server would end that session.
#[tokio::test(flavor = "current_thread")]
async fn a_close_undone_before_the_exec_does_not_cross() {
    use crate::runtime::undo_close::{handle_hold, handle_reopen};
    use phux_protocol::wire::frame::CommandResult;

    crate::runtime::test_support::local(async {
        let state = SharedState::new();
        let _ = state.with_mut(old_image_with_agent_sessions);
        let (_, seal) = capture_blob(&state).await;
        let (mut plan, _listener, _) = unexecutable_plan(&state, seal);
        let pane = phux_protocol::ids::ResourceId::local(plan.staged.blob.panes[0].wire_id);
        let closes = |plan: &mut UpgradePlan| {
            let mut bytes = Vec::new();
            let read = std::io::Read::read_to_end(&mut plan.staged.file, &mut bytes);
            assert!(read.is_ok());
            StateBlob::from_bytes(&bytes).map(|blob| blob.held_closes.len())
        };

        let token = tokio_util::sync::CancellationToken::new();
        let client = crate::state::ClientId(1);
        let held = handle_hold(&state, client, &[pane], 60_000, true, &token);
        assert_eq!(held, CommandResult::Ok);
        assert!(plan.restage(&state).is_ok());
        assert_eq!(closes(&mut plan).ok(), Some(1), "a waiting close crosses");
        let staged = plan.staged.blob.clone();

        let undone = handle_reopen(&state, &[]);
        assert!(matches!(undone, CommandResult::OkWith(_)), "{undone:?}");
        assert!(plan.restage(&state).is_ok());
        assert_eq!(plan.staged.blob, staged, "no record says it was undone");
        assert_eq!(closes(&mut plan).ok(), Some(0), "an undone close does not");
    })
    .await;
}

/// Wire ids are interned lazily, so a session or pane no client has read yet
/// has none. The upgrade must still carry it: dropping it loses the PTY.
#[tokio::test(flavor = "current_thread")]
async fn upgrade_capture_names_what_no_client_has_read() {
    let state = SharedState::new();
    state.with_mut(|s| {
        let (_session, pane) = s.seed_session("quiet");
        let bundle = crate::runtime::apps::terminal::test_support::blank_terminal(80, 24);
        s.register_resource_handle(pane, bundle.handle, bundle.token)
            .unwrap();
        let _ = s.seed_empty_session("empty").expect("seed");
        s.lifecycle_mut().set_upgrade_context(
            7,
            PathBuf::from("/nonexistent/phux.sock"),
            RuntimeFlags::default(),
        );
    });
    let identity = capture_upgrade_context(&state).unwrap().tree_identity;
    let names: Vec<&str> = identity.sessions.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"quiet"), "sessions: {names:?}");
    assert!(names.contains(&"empty"), "sessions: {names:?}");
    assert_eq!(identity.panes.len(), 1, "the live pane crosses the exec");
}

/// A session created after the capture has no wire id yet. It must still
/// count as a change, or the exec would silently drop it.
#[tokio::test(flavor = "current_thread")]
async fn a_session_created_after_capture_aborts_the_upgrade() {
    let state = SharedState::new();
    state.with_mut(|s| {
        s.lifecycle_mut().set_upgrade_context(
            7,
            PathBuf::from("/nonexistent/phux.sock"),
            RuntimeFlags::default(),
        );
    });
    let context = capture_upgrade_context(&state).unwrap();
    state.with_mut(|s| {
        let _ = s.seed_empty_session("late").expect("seed");
    });
    let outcome = reassemble_unchanged_tree(
        &state,
        context.listener_fd,
        context.listener_fd,
        &context.tree_identity,
        &[],
    );
    assert!(matches!(outcome, Err(UpgradeError::TreeChanged)));
}

#[tokio::test(flavor = "current_thread")]
async fn upgrade_carries_agent_sessions_with_their_id_and_log_tail() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(Box::pin(async {
            let state = SharedState::new();
            let (pane_wire, agent_wire, append) = state.with_mut(old_image_with_agent_sessions);
            append_records(
                &append,
                "{\"type\":\"session_start\"}\n\
                 {\"type\":\"prompt\",\"data\":{\"marker\":\"before-upgrade\"}}",
            )
            .await;
            let (blob, _seal) = capture_blob(&state).await;

            assert_eq!(
                blob.agent_sessions.len(),
                1,
                "the retained pane's is dropped"
            );
            let carried = &blob.agent_sessions[0];
            assert_eq!(Some(carried.wire_id), agent_wire.local_id());
            assert_eq!(Some(carried.parent_wire_id), pane_wire.local_id());
            assert_eq!(carried.provider, "claude");
            assert_eq!(carried.native_id.as_deref(), Some("native-1"));
            assert_eq!(carried.state.as_deref(), Some("working"));
            assert_eq!((carried.base_seq, carried.dropped), (2, 0));
            assert!(!carried.ended);
            assert_eq!(carried.records.len(), 2);
            assert!(carried.records[1].contains("before-upgrade"));

            // What crosses the exec is the serialized blob.
            let blob = StateBlob::from_bytes(&blob.to_bytes().unwrap()).unwrap();
            let resumed = SharedState::new();
            let watchers = resumed
                .with_mut(|s| {
                    crate::runtime::apps::terminal::test_support::rebuild_unwired(s, &blob)
                })
                .expect("rebuild")
                .exit_watchers;
            assert_eq!(
                watchers.len(),
                blob.panes.len() + 1,
                "every pane and the carried session get an exit watcher"
            );

            let (session, handle, parent) = resumed.with(|s| {
                let session = s
                    .idspace
                    .resource_from_wire(&agent_wire)
                    .expect("same `@N`");
                let handle = s.resources().handle(session).expect("engine").clone();
                let parent = s.idspace.resource_from_wire(&pane_wire).expect("pane");
                (session, handle, parent)
            });
            assert_eq!(handle.parent, Some(parent), "rebound to its rebuilt pane");
            let facet = resumed
                .with(|s| s.registry().resource(session).and_then(|r| r.agent.clone()))
                .expect("registered as an agent session");
            assert_eq!(
                (
                    facet.provider.as_str(),
                    facet.native_id.as_deref(),
                    facet.state.as_deref()
                ),
                ("claude", Some("native-1"), Some("working"))
            );

            let engine = handle.agent_session().unwrap();
            let cut = request_agent_session_cut(&engine.bootstrap, false)
                .await
                .expect("the resumed engine answers");
            assert_eq!(cut.base_seq, 2);
            assert_eq!(
                cut.records
                    .iter()
                    .map(|r| String::from_utf8_lossy(r).into_owned())
                    .collect::<Vec<_>>(),
                carried.records,
                "the log tail survived byte for byte"
            );
            let next = append_records(&engine.append, "{\"type\":\"stop\"}").await;
            assert_eq!(next.first_seq, 3, "the stream continues where it left off");
        }))
        .await;
}

#[tokio::test(start_paused = true)]
async fn pane_handoff_collection_aborts_at_its_aggregate_deadline() {
    let (upgrade, _receiver) = mpsc::channel(1);

    let result = collect_pane_handoffs(
        vec![(phux_core::ids::ResourceId::default(), upgrade)],
        Duration::from_secs(2),
    )
    .await;

    assert!(matches!(result, Err(UpgradeError::HandoffDeadline { .. })));
}

#[tokio::test(start_paused = true)]
async fn pane_handoffs_are_collected_concurrently() {
    let mut handles = Vec::new();
    for _ in 0..2 {
        let (sender, mut receiver) = mpsc::channel::<UpgradeHandleRequest>(1);
        tokio::spawn(async move {
            let request = receiver.recv().await.unwrap();
            tokio::time::sleep(Duration::from_millis(1_500)).await;
            let _ = request.reply.send(no_pty_handoff());
        });
        handles.push((phux_core::ids::ResourceId::default(), sender));
    }

    let handoffs = collect_pane_handoffs(handles, Duration::from_secs(2))
        .await
        .expect("two 1.5s actors fit in one 2s window only when concurrent");
    assert_eq!(handoffs.len(), 1, "the duplicate fixture pane id coalesces");
}

#[tokio::test]
async fn pane_handoff_rejects_a_half_present_pty_pair() {
    let pane = phux_core::ids::ResourceId::default();
    let (sender, mut receiver) = mpsc::channel::<UpgradeHandleRequest>(1);
    tokio::spawn(async move {
        let request = receiver.recv().await.unwrap();
        let mut handoff = no_pty_handoff();
        handoff.child_pid = Some(42);
        let _ = request.reply.send(handoff);
    });

    let result = collect_pane_handoffs(vec![(pane, sender)], Duration::from_secs(1)).await;
    assert!(matches!(
        result,
        Err(UpgradeError::InvalidPaneHandoff { pane: found }) if found == pane
    ));
}
