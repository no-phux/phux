//! A repeated execution handle is not a license to choose a different local
//! presentation. The private anchor group survives ordinary focus changes.
use super::*;

#[test]
fn portable_real_pane_effects_keep_the_captured_presentation_group() {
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
            Effect::Input {
                title: "Hold captured presentation".into(),
                initial: String::new(),
            },
        ]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        let original = state.mirror.workspace.groups[0].state.clone();
        state
            .mirror
            .workspace
            .add_group("same execution, different view".into(), a.clone());
        state.mirror.focused_resource = Some(a);
        let captured = state.mirror.workspace.groups[1].id;
        state.broadcast_layout().await;
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.overlays.asking() || !state.plugin_sessions.busy()
        })
        .await;
        assert!(state.overlays.asking(), "captured={captured:?} groups={:?} replies={:?}", state.mirror.workspace.groups, package.replies());
        assert_eq!(
            state.mirror.workspace.groups[0].state, original,
            "neither resize nor split may choose the first matching handle"
        );
        assert_eq!(state.mirror.workspace.groups[1].id, captured);
        assert_eq!(
            crate::layout::leaves(
                state.mirror.workspace.groups[1]
                    .state
                    .tree
                    .as_ref()
                    .unwrap()
            )
            .len(),
            2
        );
        assert!(
            matches!(package.replies()[0].result, EffectResult::Refused { .. }),
            "the captured single-pane tab has no resize boundary"
        );
        key(&mut state, &mut client, &mut out, "Escape").await;
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
        })
        .await;
        assert_eq!(state.mirror.workspace.groups[0].state, original);
        assert_eq!(
            crate::layout::leaves(
                state.mirror.workspace.groups[1]
                    .state
                    .tree
                    .as_ref()
                    .unwrap()
            )
            .len(),
            1
        );
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}
