//! A repeated execution handle is not a license to substitute another view.
//! The shared native projector hides duplicate handles. When that retires the
//! captured private group, the invocation must stop, not resize/split the first
//! group that happens to show the same execution.
use super::*;

#[test]
fn portable_real_captured_presentation_retirement_never_falls_back_to_another_view() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("presentation.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, _, _) = seed(&socket).await;
        let package = Package::new(vec![
            Effect::ResizePane {
                direction: ResizeDirection::Right,
                amount: 2,
            },
            Effect::OpenPane {
                pane: "board".into(),
                placement: PluginPanePlacement::Split,
            },
        ]);
        std::fs::write(
            package.dir.path().join("hold"),
            "pause this real child before its first effect",
        )
        .unwrap();
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        let original = state.mirror.workspace.groups[0].state.clone();
        state
            .mirror
            .workspace
            .add_group("same execution, different view".into(), a.clone());
        state.mirror.focused_resource = Some(a);
        let captured = state.mirror.workspace.groups[1].id;
        let document = state.mirror.workspace.clone();
        state
            .arrangement
            .as_mut()
            .unwrap()
            .write(&document)
            .await
            .unwrap();
        // Read durable entry identity before launch, without replacing the
        // still-local view. This is the same native placement evidence.
        let projected = state
            .arrangement
            .as_mut()
            .unwrap()
            .read()
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            projected.groups.len(),
            1,
            "shared native projector cannot show duplicate execution handles"
        );
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        assert_eq!(
            state.plugin_sessions.active.as_ref().unwrap().anchor_group,
            Some(captured)
        );
        state.arrangement_read_owed = true;
        state
            .settle_arrangement_read(
                &mut client,
                &mut out,
                None,
                &mut RepaintAccumulator::default(),
            )
            .await
            .unwrap();
        state
            .dispatch_batch(&mut client, &mut out, None, Vec::new())
            .await
            .unwrap();
        assert!(!state.plugin_sessions.busy() && !state.overlays.asking());
        assert!(
            package.replies().is_empty(),
            "no effect admitted through a retired private presentation"
        );
        assert_eq!(
            state.mirror.workspace.groups[0].state, original,
            "neither resize nor split may choose the first matching handle"
        );
        let mut control = Connection::connect(&socket).await.unwrap();
        let inventory = phux_client::org::fetch(
            &mut control,
            phux_protocol::wire::frame::OrgFilter::All,
            1000,
        )
        .await
        .unwrap();
        assert_eq!(inventory.resources.len(), 3, "no late disposable execution");
        drop((state, client, control));
        join_after_shutdown(shutdown, server).await;
    });
}
