//! Native cancellation against observed server execution retirement, and the
//! same explicit shutdown path used before attach disconnect/session switch.
use super::*;

#[test]
fn portable_real_target_retirement_cancels_dialog_without_retargeting() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("target.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, _) = seed(&socket).await;
        let package = Package::new(vec![pick()]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.overlays.asking()
        })
        .await;
        let mut control = Connection::connect(&socket).await.unwrap();
        let inventory = phux_client::org::fetch(
            &mut control,
            phux_protocol::wire::frame::OrgFilter::All,
            400,
        )
        .await
        .unwrap();
        let target =
            phux_client::org::live_target(inventory.resource_by_live(&a).unwrap()).unwrap();
        let command = Command::ResourceTerminate {
            operation: phux_client::org::mint_operation(),
            target,
            mode: phux_protocol::wire::frame::TerminateMode::Force,
        };
        phux_client::org::request(&mut control, 401, command)
            .await
            .unwrap();
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
        })
        .await;
        assert!(!state.overlays.asking());
        assert!(
            package.replies().is_empty(),
            "retirement must not fabricate a selection"
        );
        assert_eq!(state.mirror.focused_resource, Some(b.clone()));
        let inventory = phux_client::org::fetch(
            &mut control,
            phux_protocol::wire::frame::OrgFilter::All,
            402,
        )
        .await
        .unwrap();
        assert!(
            inventory.resource_by_live(&b).is_some(),
            "no replacement-focus resource may be killed"
        );
        drop((state, client, control));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_real_attach_shutdown_reaps_only_owned_disposable_execution() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("shutdown.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, _) = seed(&socket).await;
        let package = Package::new(vec![
            Effect::OpenPane {
                pane: "board".into(),
                placement: PluginPanePlacement::Overlay,
            },
            Effect::Input {
                title: "Hold sidecar".into(),
                initial: String::new(),
            },
        ]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.overlays.asking()
        })
        .await;
        let owned = state
            .plugin_sessions
            .active
            .as_ref()
            .unwrap()
            .owned
            .values()
            .next()
            .unwrap()
            .target
            .clone();
        assert_eq!(
            crate::attach::floating::floating_pane(&state.mirror.panes),
            Some(&owned.resource)
        );
        state.retire_extensions().await;
        assert!(!state.plugin_sessions.busy() && !state.overlays.asking());
        drop(client);
        let mut control = Connection::connect(&socket).await.unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let inventory = phux_client::org::fetch(
                    &mut control,
                    phux_protocol::wire::frame::OrgFilter::All,
                    500,
                )
                .await
                .unwrap();
                assert!(
                    inventory.resource_by_live(&a).is_some()
                        && inventory.resource_by_live(&b).is_some()
                );
                if inventory.resource_by_live(&owned.resource).is_none() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("owned exact activation stopped without an orphan");
        drop((state, control));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_real_input_escape_returns_cancellation() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("input.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed(&socket).await;
        let package = Package::new(vec![Effect::Input {
            title: "Cancel input".into(),
            initial: "initial".into(),
        }]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        key(&mut state, &mut client, &mut out, "C-M-f").await;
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
