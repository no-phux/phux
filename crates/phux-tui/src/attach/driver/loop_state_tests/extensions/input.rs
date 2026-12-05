//! Acknowledged delivery on the actual invoking connection, not a fabricated
//! success from queued bytes or a mock receipt.
use super::*;

#[test]
fn portable_real_attach_paste_waits_for_the_existing_acknowledged_receipt() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("ack.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, _) = seed(&socket).await;
        let package = Package::new(vec![
            Effect::FocusPane {
                pane: b.to_string(),
            },
            Effect::Paste {
                text: "acknowledged-original".into(),
            },
        ]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        let journal = std::rc::Rc::new(std::cell::RefCell::new(
            crate::attach::input_replay::InputReplayJournal::default(),
        ));
        state.set_input_replay(Some(journal.clone()));
        state.adopt_input_replay(&mut client).await.unwrap();
        assert!(journal.borrow().active());
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
        })
        .await;
        let replies = package.replies();
        assert_eq!(replies.len(), 2, "{replies:?}");
        assert_eq!(
            replies[1].result,
            crate::attach::plugin_session::success(EffectValue::Pasted)
        );
        assert_eq!(state.mirror.focused_resource, Some(b));
        let mut control = Connection::connect(&socket).await.unwrap();
        assert_screen_contains(&mut control, &a, "acknowledged-original").await;
        drop((state, client, control));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_real_profile_palette_row_opens_its_declared_pane() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("profile.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, _) = seed(&socket).await;
        let package = Package::new(Vec::new());
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        palette_find(&mut state, &mut client, &mut out, "portableworkspace").await;
        drive(&mut state, &mut client, &mut out, |state| {
            crate::attach::floating::floating_pane(&state.mirror.panes).is_some()
        })
        .await;
        let sidecar = crate::attach::floating::floating_pane(&state.mirror.panes).unwrap();
        assert_ne!(sidecar, &a);
        assert_ne!(sidecar, &b);
        assert!(
            state.plugin_sessions.active.is_none(),
            "an operator-opened manifest profile is not a child dialogue"
        );
        assert_eq!(
            first_group_panes(&state),
            2,
            "an overlay never steals a layout leaf"
        );
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}
