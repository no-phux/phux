//! Real captured-host path queries and committed screen reads after focus moves.
use super::*;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};

async fn write_terminal(control: &mut Connection, pane: &ResourceId, text: &str) {
    let result = control
        .request(
            900,
            Command::RouteInput {
                terminal_id: pane.clone(),
                event: InputEvent::Paste(PasteEvent {
                    data: text.as_bytes().to_vec(),
                    trust: PasteTrust::Untrusted,
                }),
            },
        )
        .await
        .unwrap()
        .into_parts()
        .0;
    assert!(matches!(result, CommandResult::Ok), "{result:?}");
}
fn committed_contains(state: &SessionLoop, pane: &ResourceId, needle: &str) -> bool {
    let Some(terminal) =
        crate::attach::pane_state::published_terminal(&state.mirror.engine_kernel, pane)
    else {
        return false;
    };
    crate::attach::copy::extract_selection_text(
        terminal,
        crate::render::overlay::CopyRequest {
            start_row: 0,
            end_row: 0,
            start_col: 0,
            end_col: 0,
            mouse_anchor_screen: None,
            rectangle: false,
            cursor_row: 0,
            cursor_col: 0,
            grab: crate::render::overlay::SelectionGrab::All,
        },
    )
    .is_some_and(|text| text.contains(needle))
}

#[test]
fn portable_real_reads_keep_original_cwd_host_and_committed_screen_after_focus() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("reads.sock");
        let root = temp.path().join("captured-cwd");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("unique-captured-🦀.txt"), "captured host file").unwrap();
        let root = root.canonicalize().unwrap();
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, _) = seed_at(&socket, Some(&root)).await;
        let package = Package::new(vec![
            Effect::FocusPane {
                pane: b.to_string(),
            },
            Effect::ListPaths {
                query: String::new(),
            },
            Effect::ReadScreen,
        ]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        let mut control = Connection::connect(&socket).await.unwrap();
        write_terminal(&mut control, &a, "captured-native-screen").await;
        write_terminal(&mut control, &b, "other-native-screen").await;
        drive(&mut state, &mut client, &mut out, |state| {
            committed_contains(state, &a, "captured-native-screen")
                && committed_contains(state, &b, "other-native-screen")
        })
        .await;
        assert_eq!(state.mirror.panes[&a].cwd.as_deref(), root.to_str());
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
        })
        .await;
        let replies = package.replies();
        assert_eq!(replies.len(), 3, "{replies:?}");
        let EffectResult::Success {
            value: EffectValue::Paths { paths, truncated },
        } = &replies[1].result
        else {
            panic!("{:?}", replies[1])
        };
        assert!(!truncated, "direct native directory browse is complete");
        assert!(
            paths.contains(&root.join("unique-captured-🦀.txt").display().to_string()),
            "{paths:?}"
        );
        let EffectResult::Success {
            value: EffectValue::Screen { text, truncated },
        } = &replies[2].result
        else {
            panic!("{:?}", replies[2])
        };
        assert!(
            !truncated && text.contains("captured-native-screen"),
            "{text:?}"
        );
        assert!(
            !text.contains("other-native-screen"),
            "a read never follows later focus"
        );
        assert_eq!(state.mirror.focused_resource, Some(b));
        drop((state, client, control));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_real_pending_path_reply_cannot_cross_catalog_replacement() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("stale-path.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed_at(&socket, Some(temp.path())).await;
        let package = Package::new(vec![Effect::ListPaths {
            query: String::new(),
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
        state.settings.catalog.generation += 1;
        state
            .dispatch_batch(&mut client, &mut out, None, Vec::new())
            .await
            .unwrap();
        assert!(!state.plugin_sessions.busy() && package.replies().is_empty());
        // A subsequent native picker uses a DIFFERENT id from the same allocator.
        let old = state.next_request_id;
        key(&mut state, &mut client, &mut out, "C-a").await;
        key(&mut state, &mut client, &mut out, "F").await;
        assert!(state.next_request_id > old);
        assert!(
            state
                .pending_path
                .as_ref()
                .is_some_and(|pending| pending.request_id >= old)
        );
        state.retire_extensions().await;
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_real_last_working_stdio_declaration_survives_invalid_manifest_reload() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("snapshot.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed(&socket).await;
        let package = Package::new(vec![pick()]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        let generation = state.settings.catalog.generation;
        std::fs::write(
            package.dir.path().join("phux-plugin.toml"),
            "invalid = [manifest",
        )
        .unwrap();
        assert!(state.settings.reload_in_place(&package.config).is_err());
        assert_eq!(state.settings.catalog.generation, generation);
        palette_find(&mut state, &mut client, &mut out, "portableproof").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.overlays.asking()
        })
        .await;
        key(&mut state, &mut client, &mut out, "Escape").await;
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
        })
        .await;
        assert!(matches!(
            package.replies()[0].result,
            EffectResult::Cancelled { .. }
        ));
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}
