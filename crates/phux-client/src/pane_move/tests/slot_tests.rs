use super::*;

#[tokio::test]
async fn same_session_move_keeps_the_selected_tab_shown_locally() {
    let session = SessionId::new(1);
    let window = WindowId::new(10);
    let snapshot = SessionSnapshot::new(session, window, tid(1))
        .with_sessions(vec![SessionInfo::new(session, "work")])
        .with_windows(vec![WindowInfo::new(window, session, "main")])
        .with_resources(vec![
            ResourceInfo::new(tid(1), window, 80, 24),
            ResourceInfo::new(tid(2), window, 80, 24),
            ResourceInfo::new(tid(3), window, 80, 24),
        ]);
    let mut initial = workspace("main", split(1, 2), 2);
    initial.add_tab(&tid(3), &tid(1)).unwrap();
    let key = "app.layout/v1/1".to_owned();
    let spec = ScriptSpec::new().state(snapshot).stored_metadata(
        Scope::Group(DEFAULT_LAYOUT_GROUP_ID),
        &key,
        initial.encode_cbor().unwrap(),
    );
    let (_dir, mut conn, server) = connect_one(spec).await;

    let outcome = move_pane(
        &mut conn,
        tid(3),
        tid(2),
        SplitDir::Vertical,
        0.6,
        std::slice::from_ref(&key),
    )
    .await
    .unwrap();
    assert!(!outcome.cross_session);
    assert_eq!(
        outcome.destination_workspace.groups[0].state.focus,
        Some(tid(3)),
        "focus follows the moved Terminal identity"
    );
    drop(conn);
    let seen = server.await.unwrap();
    assert!(spawned_or_moved(&seen).is_empty());
    let written = seen
        .iter()
        .find_map(|frame| match frame {
            FrameKind::SetMetadata {
                key: sent, value, ..
            } if sent == &key => ArrangementDoc::decode_cbor(value).ok(),
            _ => None,
        })
        .expect("move write");
    assert_eq!(written.slots, initial.slots, "showing the tab stays local");
}

#[tokio::test]
async fn named_cross_session_move_accepts_a_hidden_destination_tab() {
    let (source_key, destination_key) = projection_keys();
    let with_destination_tab = |moved| {
        let mut state = snapshot(moved, true);
        state
            .resources
            .push(ResourceInfo::new(tid(4), WindowId::new(20), 80, 24));
        state
    };
    let mut destination = workspace("target", LayoutNode::Leaf(tid(3)), 3);
    destination.add_tab(&tid(4), &tid(3)).unwrap();
    let group = Scope::Group(DEFAULT_LAYOUT_GROUP_ID);
    let spec = ScriptSpec::new()
        .states([with_destination_tab(false), with_destination_tab(true)])
        .move_result(MoveResult::Ok(tid(1)))
        .stored_metadata(
            group.clone(),
            &source_key,
            workspace("origin", split(1, 2), 1).encode_cbor().unwrap(),
        )
        .stored_metadata(group, &destination_key, destination.encode_cbor().unwrap());
    let (_dir, mut conn, server) = connect_one(spec).await;
    let keys = [source_key, destination_key];

    let result = move_pane(&mut conn, tid(1), tid(4), SplitDir::Horizontal, 0.5, &keys)
        .await
        .unwrap();
    let document = result.destination_workspace;
    let group = document.active_group().unwrap();
    assert_eq!(group.tree, Some(split(3, 1)));
    assert_eq!(document.slots, destination.slots);
    drop(conn);
    assert_eq!(
        spawned_or_moved(&server.await.unwrap()),
        vec![(tid(1), tid(4))]
    );
}
