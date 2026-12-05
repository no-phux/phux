//! Real completion and delayed receipt regressions discovered in the bounded
//! authority/lifetime review. Native receipt is data, not a child continuation.
use super::*;

#[test]
fn portable_real_retired_child_failure_is_drained_and_visible_to_the_same_caller() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("failed-child.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed(&socket).await;
        let package = Package::new(Vec::new());
        std::fs::write(package.dir.path().join("action.py"), "import json, sys\njson.loads(sys.stdin.readline())\nsys.stderr.write('native-child-exit-failure')\nsys.exit(17)\n").unwrap();
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive_with_output(&mut state, &mut client, &mut out, |state, output| {
            !state.plugin_sessions.busy()
                && String::from_utf8_lossy(output).contains("native-child-exit-failure")
        })
        .await;
        assert!(
            state.overlays.is_active(),
            "actual runtime failure, never fabricated success or a silent drop"
        );
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_real_late_ack_is_not_a_retired_plugin_reply_and_keeps_unrelated_user_input() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("late-ack.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, _) = seed(&socket).await;
        let package = Package::new(vec![Effect::Paste {
            text: "committed-old-paste".into(),
        }]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        let journal = std::rc::Rc::new(std::cell::RefCell::new(
            crate::attach::input_replay::InputReplayJournal::default(),
        ));
        state.set_input_replay(Some(journal.clone()));
        state.adopt_input_replay(&mut client).await.unwrap();
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive(&mut state, &mut client, &mut out, |state| {
            matches!(
                state
                    .plugin_sessions
                    .active
                    .as_ref()
                    .and_then(|invocation| invocation.pending.as_ref()),
                Some(crate::attach::plugin_session::Pending::Paste { result: None, .. })
            )
        })
        .await;
        key(&mut state, &mut client, &mut out, "C-a").await;
        key(&mut state, &mut client, &mut out, "o").await;
        assert_eq!(state.mirror.focused_resource, Some(b.clone()));
        state
            .dispatch_batch(
                &mut client,
                &mut out,
                None,
                vec![InputEvent::Paste(phux_protocol::input::paste::PasteEvent {
                    data: b"ordinary-user-paste".to_vec(),
                    trust: phux_protocol::input::paste::PasteTrust::Untrusted,
                })],
            )
            .await
            .unwrap();
        assert!(journal.borrow().must_order_after(&a));
        state.settings.catalog.generation += 1;
        let receipt = tokio::time::timeout(Duration::from_secs(5), async {
            // on_server_frame drains an entire native burst, including receipts
            // AFTER the initial frame. Observe the authoritative journal, not
            // just the first frame supplied to that real handler.
            while journal.borrow().must_order_after(&a) || journal.borrow().must_order_after(&b) {
                let frame = client.recv().await.unwrap();
                state
                    .on_server_frame(&mut client, &mut out, None, Ok(frame))
                    .await
                    .unwrap();
            }
        })
        .await;
        assert!(receipt.is_ok(), "actual native acknowledgement arrived");
        assert!(!journal.borrow().delivery_fenced(&a) && !journal.borrow().delivery_fenced(&b));
        state
            .dispatch_batch(&mut client, &mut out, None, Vec::new())
            .await
            .unwrap();
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
                && !journal.borrow().must_order_after(&a)
                && !journal.borrow().must_order_after(&b)
        })
        .await;
        assert!(
            package.replies().is_empty(),
            "a receipt cannot resume a retired catalog owner"
        );
        let mut control = Connection::connect(&socket).await.unwrap();
        assert_screen_contains(&mut control, &a, "committed-old-paste").await;
        assert_screen_contains(&mut control, &b, "ordinary-user-paste").await;
        drop((state, client, control));
        join_after_shutdown(shutdown, server).await;
    });
}
