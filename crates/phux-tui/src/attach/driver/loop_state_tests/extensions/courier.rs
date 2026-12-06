//! Two actual clients launch the SAME plugin revision concurrently. Each pane
//! consumes only its own invocation's atomically published captured pane facts.
use super::*;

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
print('private-target=' + facts['captured']['pane'], flush=True)
print('courier-token=' + courier.name[-6:], flush=True)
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
        let name = first_path.file_name().unwrap().to_str().unwrap();
        assert_screen_contains(
            &mut control,
            &first_pane,
            &format!("courier-token={}", &name[name.len().saturating_sub(6)..]),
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
