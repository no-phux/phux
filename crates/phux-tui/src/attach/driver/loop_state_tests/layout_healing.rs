/// A resize of the active window's layout sends `RESIZE_TERMINAL` for the
/// leaves whose rect moved (`C-a H` once moved only the divider).
#[tokio::test(flavor = "current_thread")]
async fn resize_pane_resizes_the_panes_whose_tiles_moved() {
    use crate::layout::{Group, LayoutNode, LayoutState, SplitDir, split_at};
    let (mut state, mut client, mut server, mut out) =
        bootstrapped_loop_with(ServerFeatureSet::new()).await;
    use_shipped_settings(&mut state);
    let (left, right) = (ResourceId::local(1), ResourceId::local(2));
    let tree = split_at(
        &LayoutNode::Leaf(left.clone()),
        &left,
        &right,
        SplitDir::Horizontal,
        0.5,
    )
    .expect("split");
    state.mirror.workspace = ArrangementDoc {
        groups: vec![Group::new(
            "0".to_owned(),
            LayoutState {
                tree: Some(tree),
                focus: Some(right.clone()),
            },
        )],
        active: 0, slots: Vec::new(), 
    };
    state.mirror.focused_resource = Some(right.clone());
    drop(frames_sent(&mut client, &mut server).await);

    let press = chord_press;
    // Layout actions wait for the initial shared layout read.
    state.layout_read_complete = true;
    // The loop's own sidebar, so only the resize can change the geometry.
    let sidebar = state.sidebar();
    state
        .dispatch_batch(
            &mut client,
            &mut out,
            sidebar,
            vec![press("C-a"), press("H")],
        )
        .await
        .expect("dispatch");

    let resized: Vec<ResourceId> = frames_sent(&mut client, &mut server)
        .await
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::ResizeTerminal { terminal_id, .. } => Some(terminal_id),
            _ => None,
        })
        .collect();
    assert!(
        resized.contains(&left) && resized.contains(&right),
        "both tiles moved, so both PTYs must be resized; sent {resized:?}"
    );
    drop(client);
    drop(server);
}

/// #1207: a session with no arrangement record must not hide its panes:
/// each gets a place, focus stays, a peer's pane stays out, and it is saved.
/// R15: a member a stored record leaves out was closed on purpose, so it
/// stays unarranged and nothing is written back.
#[tokio::test(flavor = "current_thread")]
async fn a_missing_layout_places_every_session_pane_and_a_stored_one_keeps_closed_views() {
    let focus = ResourceId::local(1);
    let hidden = ResourceId::local(4);
    let foreign = ResourceId::local(7);
    for stored in [None, Some(ArrangementDoc::single(focus.clone()))] {
        let attached = FrameKind::Attached {
            attach_id: 1,
            initial_client_id: ClientId::new(1),
            snapshot: SessionSnapshot::new(SessionId::new(1), WindowId::new(1), focus.clone())
                .with_sessions(vec![
                    SessionInfo::new(SessionId::new(1), "default"),
                    SessionInfo::new(SessionId::new(2), "other"),
                ])
                .with_windows(vec![
                    WindowInfo::new(WindowId::new(1), SessionId::new(1), "window-0"),
                    WindowInfo::new(WindowId::new(2), SessionId::new(2), "window-0"),
                ])
                .with_resources(vec![
                    ResourceInfo::new(focus.clone(), WindowId::new(1), 80, 24),
                    ResourceInfo::new(hidden.clone(), WindowId::new(1), 80, 24),
                    ResourceInfo::new(foreign.clone(), WindowId::new(2), 80, 24),
                ]),
        };
        let LoopRig {
            mut state,
            mut client,
            server: _server,
            mut out,
        } = Box::pin(LoopRig::plain().bootstrapped(attached)).await;
        state
            .emit_deferred_bootstrap_outbound(&mut client)
            .await
            .unwrap();
        let absent = stored.is_none();
        settle_layout(&mut state, &mut client, &mut out, stored).await;

        let leaves: Vec<ResourceId> = state
            .mirror
            .workspace
            .groups
            .iter()
            .filter_map(|group| group.state.tree.as_ref())
            .flat_map(crate::layout::leaves)
            .collect();
        assert_eq!(state.mirror.workspace.active, 0);
        assert_eq!(state.mirror.focused_resource.as_ref(), Some(&focus));
        let record = stored_layout(&state);
        if absent {
            assert_eq!(leaves, [focus.clone(), hidden.clone()]);
            let saved = record.stored.as_ref().expect("the healed layout is saved");
            assert_eq!(saved.groups.len(), 2);
        } else {
            assert_eq!(leaves, std::slice::from_ref(&focus));
            assert_eq!(state.mirror.unarranged_members(), vec![hidden.clone()]);
            assert_eq!(record.writes, 0, "a deliberate closed view is not written back");
        }
    }
}

// ---------- repaint classification (the flicker fix) ----------
