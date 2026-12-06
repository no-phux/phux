//! Two actual clients launch the SAME plugin revision concurrently. Each pane
//! consumes only its own invocation's atomically published captured pane facts.
use super::*;

async fn reopen_when_idle(
    store: &phux_plugin::InvocationStore,
    receipt: &phux_plugin::InvocationReceipt,
) -> phux_plugin::InvocationLease {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        match store.reopen(receipt) {
            Ok(pin) => return pin,
            Err(error) => {
                assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock, "{error}");
                assert!(std::time::Instant::now() < deadline, "store remained busy");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }
}

fn sidecar_package() -> Package {
    let package = Package::new(vec![
        Effect::ReadPanes,
        Effect::OpenPane {
            pane: "board".into(),
            placement: PluginPanePlacement::Overlay,
        },
        Effect::Input {
            title: "Hold private courier".into(),
            initial: String::new(),
        },
    ]);
    let manifest = package.dir.path().join("phux-plugin.toml");
    let source = std::fs::read_to_string(&manifest).unwrap().replace(
        "command = [\"/bin/cat\"]",
        "command = [\"python3\", \"pane.py\"]",
    );
    std::fs::write(manifest, source).unwrap();
    std::fs::write(
        package.dir.path().join("pane.py"),
        r"import json, os, time
from pathlib import Path
courier = Path(os.environ['PHUX_PLUGIN_INVOCATION'])
facts = json.loads((courier / 'facts.json').read_text())
record = json.loads((courier.parent / 'receipt.json').read_text())
evidence = json.loads(record['evidence'])
assert record['path'] == str(courier)
assert evidence['host'] == 'phux-tui-v1' and evidence['creations']
(courier / 'admission-observed.json').write_text(json.dumps(evidence))
print('private-target=' + facts['captured']['pane'], flush=True)
print('courier-token=' + str(courier)[-20:], flush=True)
while True:
    time.sleep(1)
",
    )
    .unwrap();
    package
}
async fn hold_sidecar(
    state: &mut SessionLoop,
    client: &mut Connection,
    out: &mut Vec<u8>,
) -> ResourceId {
    key(state, client, out, "C-M-f").await;
    drive(state, client, out, |state| state.overlays.asking()).await;
    state
        .plugin_sessions
        .active
        .as_ref()
        .unwrap()
        .owned
        .values()
        .next()
        .unwrap()
        .target
        .resource
        .clone()
}

#[test]
fn portable_real_invocation_couriers_are_isolated_and_pinned_through_pane_cleanup() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("courier.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let (a, b, _) = seed(&socket).await;
        let package = sidecar_package();
        let (mut first, mut first_client, mut first_out) = Box::pin(open(&socket)).await;
        let (mut second, mut second_client, mut second_out) = Box::pin(open(&socket)).await;
        package.install(&mut first);
        package.install(&mut second);
        let first_pane = hold_sidecar(&mut first, &mut first_client, &mut first_out).await;
        let first_path = package.invocation_path();
        key(&mut second, &mut second_client, &mut second_out, "C-a").await;
        key(&mut second, &mut second_client, &mut second_out, "o").await;
        assert_eq!(second.mirror.focused_resource, Some(b.clone()));
        let second_pane = hold_sidecar(&mut second, &mut second_client, &mut second_out).await;
        let second_path = package.invocation_path();
        assert_ne!(first_path, second_path);
        assert!(first_path.exists() && second_path.exists());
        let mut control = Connection::connect(&socket).await.unwrap();
        assert_screen_contains(&mut control, &first_pane, &format!("private-target={a}")).await;
        assert_screen_contains(&mut control, &second_pane, &format!("private-target={b}")).await;
        let name = first_path.to_str().unwrap();
        assert_screen_contains(
            &mut control,
            &first_pane,
            &format!("courier-token={}", &name[name.len().saturating_sub(20)..]),
        )
        .await;
        first.retire_extensions().await;
        assert!(
            !first_path.exists(),
            "courier released after exact owned execution retirement"
        );
        assert!(
            second_path.exists(),
            "another invocation's courier must remain pinned"
        );
        assert_screen_contains(&mut control, &second_pane, &format!("private-target={b}")).await;
        second.retire_extensions().await;
        assert!(!second_path.exists());
        let inventory = phux_client::org::fetch(
            &mut control,
            phux_protocol::wire::frame::OrgFilter::All,
            1000,
        )
        .await
        .unwrap();
        assert_eq!(
            inventory.resources.len(),
            3,
            "only invocation-created sidecars retired"
        );
        drop((first, second, first_client, second_client, control));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_real_pending_creation_is_owned_across_disable_and_drop_without_late_presentation() {
    phux_server_testkit::run_local(async {
        for drop_owner in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let socket = temp.path().join("pending-create.sock");
            let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
            drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
            let (a, b, foreign) = seed(&socket).await;
            let package = sidecar_package();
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
            let invocation = state.plugin_sessions.active.as_ref().unwrap();
            assert!(
                invocation.owned.is_empty(),
                "native result not yet admitted by the frontend"
            );
            assert!(crate::attach::floating::floating_pane(&state.mirror.panes).is_none());
            let original_client = invocation.context.client;
            let mut control = Connection::connect(&socket).await.unwrap();
            let owned = wait_created_native(&mut control, &[&a, &b, &foreign]).await;
            assert_screen_contains(
                &mut control,
                &owned.resource,
                &format!("private-target={a}"),
            )
            .await;
            assert_admitted_before_native_exec(&path, original_client, &a, &socket);
            let nonce = client.server_id().unwrap().to_vec();
            if drop_owner {
                drop(state);
                let (mut fresh, fresh_client, _) = Box::pin(open_target(&socket, "foreign")).await;
                assert_eq!(fresh.mirror.focused_resource, Some(foreign.clone()));
                assert!(!fresh.plugin_sessions.busy() && !fresh.overlays.asking());
                fresh.retire_extensions().await;
                drop((fresh, fresh_client));
            } else {
                let source = std::fs::read_to_string(&package.config).unwrap();
                std::fs::write(&package.config, format!("{source}\nenabled = false\n")).unwrap();
                assert!(crate::attach::driver::config_ui::adopt_config_reload(
                    &mut state.settings,
                    &mut state.overlays,
                    &mut state.sidebar_painter,
                    &package.config
                ));
                drive(&mut state, &mut client, &mut out, |state| {
                    !state.plugin_sessions.busy()
                })
                .await;
                assert!(!state.overlays.asking());
                assert!(crate::attach::floating::floating_pane(&state.mirror.panes).is_none());
                drop(state);
            }
            assert_only_originals_remain(&mut control, &[&a, &b, &foreign]).await;
            crate::attach::plugin_session::courier::recovery::run(socket.clone(), nonce).await;
            tokio::time::timeout(Duration::from_secs(3), async {
                while path.exists() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("confirmed courier data cleanup completed");
            assert!(!package.replies().iter().any(|reply| matches!(
                reply.result,
                EffectResult::Success {
                    value: EffectValue::Opened { .. }
                }
            )));
            drop((client, control));
            join_after_shutdown(shutdown, server).await;
        }
    });
}

pub(super) async fn assert_only_originals_remain(
    control: &mut Connection,
    originals: &[&ResourceId],
) {
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let inventory =
                phux_client::org::fetch(control, phux_protocol::wire::frame::OrgFilter::All, 7200)
                    .await
                    .unwrap();
            assert!(
                originals
                    .iter()
                    .all(|id| inventory.resource_by_live(id).is_some())
            );
            if inventory.resources.len() == originals.len() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("late exact creation was retired, not abandoned");
}

pub(super) async fn wait_created_native(
    control: &mut Connection,
    originals: &[&ResourceId],
) -> phux_protocol::wire::frame::LiveTarget {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let inventory =
                phux_client::org::fetch(control, phux_protocol::wire::frame::OrgFilter::All, 7100)
                    .await
                    .unwrap();
            if let Some(target) = inventory
                .resources
                .iter()
                .filter_map(phux_client::org::live_target)
                .find(|target| !originals.contains(&&target.resource))
            {
                break target;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap()
}
fn assert_admitted_before_native_exec(
    path: &std::path::Path,
    client: Option<u32>,
    anchor: &ResourceId,
    socket: &std::path::Path,
) {
    let admission: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(path.join("admission-observed.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(admission["client"], serde_json::json!(client));
    assert_eq!(
        admission["presentation"]["resource_handle"],
        anchor.to_string()
    );
    assert_eq!(admission["socket"], socket.display().to_string());
    assert_eq!(admission["creations"].as_array().unwrap().len(), 1);
    assert!(
        admission["creations"][0]["operation"]
            .as_array()
            .unwrap()
            .iter()
            .any(|byte| byte.as_u64() != Some(0))
    );
}

#[test]
fn portable_real_unknown_retirement_preserves_same_path_and_recovery_retries_cleanup_only() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("uncertain-retirement.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        let originals = seed(&socket).await;
        let package = sidecar_package();
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        let _ = hold_sidecar(&mut state, &mut client, &mut out).await;
        let path = package.invocation_path();
        let invocation = state.plugin_sessions.active.as_mut().unwrap();
        let pane = invocation.owned.values().next().unwrap().clone();
        let native_worker_pin = invocation.courier.as_ref().unwrap().clone();
        let store = invocation.session.invocation_lease().unwrap().store();
        let mut uncertain = invocation.control.take().unwrap();
        // Withhold this test-owned connection's single termination write, so
        // acknowledgement expiry is deterministic without a fake RPC server.
        uncertain.cork();
        uncertain.set_reply_deadline(Some(Duration::from_millis(20)));
        let result = crate::attach::plugin_session::retirement::close(&mut uncertain, &pane).await;
        assert!(
            matches!(result, Err(EffectResult::UnknownDelivery { .. })),
            "lost acknowledgement/observation is not retirement: {result:?}"
        );
        state.retire_extensions().await;
        assert!(
            path.exists(),
            "no live UI lease remains; durable handoff must retain the exact path"
        );
        let receipt = store
            .entries()
            .unwrap()
            .into_iter()
            .filter_map(|entry| entry.receipt)
            .find(|receipt| receipt.invocation_path() == path)
            .unwrap();
        let evidence: serde_json::Value =
            serde_json::from_str(receipt.evidence().unwrap()).unwrap();
        assert_eq!(evidence["retired"], true);
        assert_eq!(
            evidence["creations"][0]["execution"]["activation"],
            pane.target.activation.get()
        );
        let mut observed = Connection::connect(&socket).await.unwrap();
        let live = phux_client::org::fetch(
            &mut observed,
            phux_protocol::wire::frame::OrgFilter::Resource(pane.resource.unwrap()),
            7250,
        )
        .await
        .unwrap();
        let original = live
            .resource(&pane.resource.unwrap())
            .unwrap()
            .activation
            .unwrap();
        assert_eq!(original.id, pane.target.activation);
        assert!(
            !phux_client::org::is_inactive(Some(original.state)),
            "the unconfirmed execution really remains live after UI teardown"
        );
        let facts = std::fs::read(path.join("facts.json")).unwrap();
        // Deliver exactly the withheld cleanup once, then discard its ACK.
        uncertain.uncork().await.unwrap();
        drop((uncertain, observed));
        let pin = reopen_when_idle(&store, &receipt).await;
        assert_eq!(pin.path(), path);
        drop(pin);
        let nonce = client.server_id().unwrap().to_vec();
        crate::attach::plugin_session::courier::recovery::run(socket.clone(), nonce.clone()).await;
        assert!(
            path.exists(),
            "WouldBlock must retain data while a same-path reader is pinned"
        );
        assert_eq!(std::fs::read(path.join("facts.json")).unwrap(), facts);
        drop(native_worker_pin);
        crate::attach::plugin_session::courier::recovery::run(socket.clone(), nonce).await;
        assert!(
            !path.exists(),
            "only proven retirement plus the last pin releases courier data"
        );
        let mut control = Connection::connect(&socket).await.unwrap();
        let inventory = phux_client::org::fetch(
            &mut control,
            phux_protocol::wire::frame::OrgFilter::All,
            7300,
        )
        .await
        .unwrap();
        assert_eq!(inventory.resources.len(), 3, "recovery never replays Open");
        assert!(
            [originals.0, originals.1, originals.2]
                .iter()
                .all(|id| inventory.resource_by_live(id).is_some())
        );
        drop((state, client, control));
        join_after_shutdown(shutdown, server).await;
    });
}

#[test]
fn portable_real_preservation_refusal_prevents_native_creation_dispatch() {
    phux_server_testkit::run_local(async {
        let temp = tempfile::tempdir().unwrap();
        let socket = temp.path().join("preserve-refusal.sock");
        let (shutdown, server) = spawn_server_seed_pty_no_cmd(socket.clone(), None);
        drop(wait_for_raw_socket(&socket, SOCKET_CONNECT_DEADLINE).await);
        seed(&socket).await;
        let package = Package::new(vec![Effect::OpenPane {
            pane: "board".into(),
            placement: PluginPanePlacement::Overlay,
        }]);
        let hold = package.dir.path().join("hold");
        std::fs::write(&hold, "held before first request").unwrap();
        let (mut state, mut client, mut out) = Box::pin(open(&socket)).await;
        package.install(&mut state);
        key(&mut state, &mut client, &mut out, "C-M-f").await;
        drive(&mut state, &mut client, &mut out, |_| {
            std::path::Path::new(&format!("{}.hello", package.log.display())).exists()
        })
        .await;
        let lease = state
            .plugin_sessions
            .active
            .as_ref()
            .unwrap()
            .session
            .invocation_lease()
            .unwrap();
        let store = lease.store();
        let receipt = store
            .preserve(
                &lease,
                "test-owned preservation refusal; no native create submitted",
            )
            .unwrap();
        std::fs::remove_file(hold).unwrap();
        drive(&mut state, &mut client, &mut out, |state| {
            !state.plugin_sessions.busy()
        })
        .await;
        assert!(
            matches!(&package.replies()[0].result, EffectResult::Refused { reason } if reason.contains("not dispatched"))
        );
        assert!(crate::attach::floating::floating_pane(&state.mirror.panes).is_none());
        let mut control = Connection::connect(&socket).await.unwrap();
        let inventory = phux_client::org::fetch(
            &mut control,
            phux_protocol::wire::frame::OrgFilter::All,
            7400,
        )
        .await
        .unwrap();
        assert_eq!(
            inventory.resources.len(),
            3,
            "failed preservation grants no native dispatch"
        );
        drop(lease);
        // This test host knows no native work was submitted. Busy pins/store
        // contention permit retrying data cleanup only, never the native Open.
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                match store.resolve(&receipt) {
                    Ok(()) => break,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    Err(error) => panic!("no-creation courier cleanup failed: {error}"),
                }
            }
        })
        .await
        .expect("no-creation courier pins released");
        drop((state, client, control));
        join_after_shutdown(shutdown, server).await;
    });
}
