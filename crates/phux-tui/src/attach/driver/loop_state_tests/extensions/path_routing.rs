//! Concurrent REAL native picker and portable `PathQuery` share one id allocator,
//! but never consume each other's replies. Warming remains a partial read.
use super::*;
#[test]
fn portable_real_path_search_and_native_picker_replies_are_independent() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("routing.sock");
        let marker = "coexist-native-row.txt";
        std::fs::write(temp.path().join(marker), "native row").unwrap();
        std::fs::write(
            temp.path().join("portable-only-proof-file.txt"),
            "portable row",
        )
        .unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed_at(&socket, Some(&root)).await;
        let package = Package::new(vec![Effect::ListPaths {
            query: "portable-only-proof-file".into(),
        }]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive(&mut state, &mut client, &mut out, |state| {
            matches!(
                state
                    .plugin_sessions
                    .active
                    .as_ref()
                    .and_then(|invocation| invocation.pending.as_ref()),
                Some(crate::attach::plugin_session::Pending::Paths(_))
            )
        })
        .await;
        let Some(crate::attach::plugin_session::Pending::Paths(wait)) = state
            .plugin_sessions
            .active
            .as_ref()
            .unwrap()
            .pending
            .as_ref()
        else {
            panic!("real path request pending")
        };
        let portable_id = wait.request_id;
        key(&mut state, &mut client, &mut out, "C-a").await;
        key(&mut state, &mut client, &mut out, "F").await;
        assert_ne!(state.pending_path.as_ref().unwrap().request_id, portable_id);
        drive_with_output(&mut state, &mut client, &mut out, |state, output| {
            !state.plugin_sessions.busy()
                && !package.replies().is_empty()
                && String::from_utf8_lossy(output).contains(marker)
        })
        .await;
        let reply = package.replies();
        let EffectResult::Success {
            value: EffectValue::Paths { paths, .. },
        } = &reply[0].result
        else {
            panic!("{reply:?}")
        };
        assert!(
            !paths.iter().any(|path| path.ends_with(marker)),
            "portable needle never receives the native picker's unfiltered directory browse"
        );
        assert!(
            state.overlays.path_search().is_some(),
            "native picker still owns its own rendered results"
        );
        key(&mut state, &mut client, &mut out, "Escape").await;
        state.retire_extensions().await;
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}
