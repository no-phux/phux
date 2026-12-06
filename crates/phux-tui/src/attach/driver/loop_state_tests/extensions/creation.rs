//! A native receipt is data, not permission to present a retired execution.
use super::courier::{assert_only_originals_remain, wait_created_native};
use super::*;

#[test]
fn portable_committed_without_live_target_remains_inspectable_after_retirement() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("receipt.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let _ = seed(&socket).await;
        let package = Package::new(vec![Effect::Input {
            title: "Hold receipt".into(),
            initial: String::new(),
        }]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state.overlays.asking()
        })
        .await;
        let invocation = state.plugin_sessions.active.as_mut().unwrap();
        let path = package.invocation_path();
        let lease = invocation.session.invocation_lease().unwrap();
        let store = lease.store();
        let courier = crate::attach::plugin_session::courier::Courier::new(
            lease,
            socket.clone(),
            invocation.server.clone(),
            invocation
                .context
                .target
                .authority
                .as_ref()
                .unwrap()
                .parse()
                .unwrap(),
            invocation
                .context
                .target
                .session
                .as_ref()
                .unwrap()
                .parse()
                .unwrap(),
            invocation.context.client,
            invocation.context.target.clone(),
        );
        invocation.courier = Some(courier.clone());
        let operation = phux_client::org::mint_operation();
        courier.prepare(operation).await.unwrap();
        let receipt = phux_protocol::wire::frame::Committed::new(
            operation,
            phux_protocol::ids::Revision::new(9),
        )
        .with_session(Some(
            invocation
                .context
                .target
                .session
                .as_ref()
                .unwrap()
                .parse()
                .unwrap(),
        ))
        .with_resource(Some(
            phux_protocol::ids::ResourceKey::new([55; 16]).unwrap(),
        ))
        .with_members(Some(3));
        assert!(receipt.target.is_none());
        courier.created(operation, &receipt).await.unwrap();
        courier
            .created(operation, &receipt.clone().with_members(Some(99)))
            .await
            .unwrap();
        drop(courier);
        state.retire_extensions().await;
        assert!(
            path.exists(),
            "missing target cannot authorize courier release"
        );
        let retained = store
            .entries()
            .unwrap()
            .into_iter()
            .filter_map(|entry| entry.receipt)
            .find(|entry| entry.invocation_path() == path)
            .unwrap();
        let evidence: serde_json::Value =
            serde_json::from_str(retained.evidence().unwrap()).unwrap();
        assert!(evidence["creations"][0]["execution"].is_null());
        let encoded: Vec<u8> =
            serde_json::from_value(evidence["creations"][0]["committed_frame"].clone()).unwrap();
        let (frame, tail) = FrameKind::decode(&encoded).unwrap();
        assert!(tail.is_empty());
        assert!(
            matches!(frame, FrameKind::CommandResult {
            result: phux_protocol::wire::frame::CommandResult::OkWith(
                phux_protocol::wire::frame::CommandValue::Committed(ref original)), ..
        } if original.as_ref() == &receipt),
            "all immutable receipt fields survive without a live target"
        );
        drop((state, client));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_real_created_execution_retired_before_result_admission_is_not_opened() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("retired-create.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, foreign) = seed(&socket).await;
        let package = Package::new(vec![Effect::OpenPane {
            pane: "board".into(),
            placement: PluginPanePlacement::Overlay,
        }]);
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive(&mut state, &mut client, &mut out, |state| {
            state
                .plugin_sessions
                .active
                .as_ref()
                .is_some_and(|invocation| invocation.pending_create.is_some())
        })
        .await;
        let path = package.invocation_path();
        let mut control = Connection::connect(&socket).await.unwrap();
        let target = wait_created_native(&mut control, &[&a, &b, &foreign]).await;
        // Let the real RPC and durable witness complete, but do not admit its
        // private continuation into the UI until another native client closes it.
        tokio::time::timeout(Duration::from_secs(12), async {
            while !state
                .plugin_sessions
                .active
                .as_ref()
                .unwrap()
                .pending_create
                .as_ref()
                .unwrap()
                .ready()
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert!(
            state
                .plugin_sessions
                .active
                .as_ref()
                .unwrap()
                .owned
                .is_empty()
        );
        phux_client::org::request(
            &mut control,
            7500,
            Command::ResourceTerminate {
                operation: phux_client::org::mint_operation(),
                target,
                mode: phux_protocol::wire::frame::TerminateMode::Force,
            },
        )
        .await
        .unwrap();
        assert_only_originals_remain(&mut control, &[&a, &b, &foreign]).await;
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
        })
        .await;
        assert!(
            matches!(
                package.replies()[0].result,
                EffectResult::Refused { .. } | EffectResult::UnknownDelivery { .. }
            ),
            "a retired native receipt never authorizes Opened"
        );
        assert!(crate::attach::floating::floating_pane(&state.mirror.panes).is_none());
        assert!(
            !path.exists(),
            "proven exact retirement releases the original courier"
        );
        drop((state, client, control));
        join_after_shutdown(shutdown, server).await;
    });
}
