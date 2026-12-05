//! Inspect the production sink in a private process: its `OnceLock` never leaks
//! between these assertions and unrelated parallel tests.

use std::path::Path;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::FrameKind;

use crate::test_support::terminal::Replica;

#[test]
fn sends_are_traced_under_control_once_and_only_on_admission() {
    const CHILD: &str = "RUNE_TEST_SEND_HOPS";
    const NAME: &str =
        "desk::input::tests::echo_hops::sends_are_traced_under_control_once_and_only_on_admission";
    if let Some(path) = std::env::var_os(CHILD) {
        check_admission(Path::new(&path));
        check_no_admission(Path::new(&path));
        return;
    }
    let directory = tempfile::tempdir().expect("private hop directory");
    let path = directory.path().join("hops.tsv");
    let result = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
        .env(CHILD, &path)
        .env("PHUX_ECHO_HOPS", &path)
        .output()
        .expect("hop child");
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success() && stdout.contains("test result: ok. 1 passed;"),
        "{NAME}:\n{stdout}{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn sends(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            assert_eq!(fields.len(), 3);
            assert_eq!(fields[0], std::process::id().to_string());
            assert!(fields[2].parse::<u128>().expect("timestamp") > 0);
            fields[1] == "send"
        })
        .count()
}

fn check_admission(path: &Path) {
    let replica = Replica::new(20, 4, 2);
    let mut desk = replica.window();
    replica.show(&mut desk);
    desk.connection.tabs.list.push(crate::desk::Tab {
        id: [7; 16],
        name: "synced".into(),
        resources: [1, 2].map(ResourceId::local).to_vec(),
        active: true,
        locked: false,
    });
    desk.toggle_sync();
    let client = replica.client.clone();
    assert!(client.with_control(|control| control.input_ready(&replica.terminal)));
    assert!(client.with_control(|control| control.input_ready(&ResourceId::local(2))));
    let _ = client.take_outbound();
    let baseline = sends(path);
    let (compete, competing) = std::sync::mpsc::channel();
    let (started, start) = std::sync::mpsc::channel();
    let drain_path = path.to_owned();
    // The driver uses this same control mutex to take outbound frames. It
    // starts competing at the focused admission; the broadcast invocation
    // inspects the hop while send_input still holds that mutex.
    let drain = std::thread::spawn(move || {
        competing
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("focused admission");
        started.send(()).expect("sender waits");
        let outbound = client.take_outbound();
        (outbound, sends(&drain_path))
    });
    desk.send_input(None, |control, terminal| {
        if terminal == &replica.terminal {
            assert!(control.send_text(terminal, "x"));
            assert_eq!(sends(path), baseline, "not traced before admission");
            compete.send(()).expect("driver waits");
            start
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("driver starts competing");
            return true;
        }
        assert_eq!(terminal, &ResourceId::local(2), "real broadcast path");
        assert!(control.input_ready(&replica.terminal));
        assert_eq!(
            sends(path),
            baseline + 1,
            "send is recorded before control unlock"
        );
        control.send_text(terminal, "x")
    });
    let (outbound, observed) = drain.join().expect("outbound drainer");
    assert_eq!(
        outbound.len(),
        2,
        "focused input and broadcast remain intact"
    );
    let targets: Vec<_> = outbound
        .iter()
        .map(|bytes| {
            let (FrameKind::InputKey { terminal_id, .. }, []) =
                FrameKind::decode(bytes).expect("queued key")
            else {
                panic!("focused input and broadcast must remain key frames");
            };
            terminal_id
        })
        .collect();
    assert_eq!(targets, [1, 2].map(ResourceId::local));
    assert_eq!(observed, baseline + 1);
    assert_eq!(
        sends(path),
        baseline + 1,
        "broadcast does not duplicate send"
    );
    // Embedded feed and non-receive activity must not invent socket receipts.
    replica.client.wake();
    phux_client_runtime::Listener::on_activity(&crate::desk::link::Wake(std::sync::Arc::new(
        || {},
    )));
    assert!(
        !std::fs::read_to_string(path)
            .expect("trace")
            .contains("\tclient_recv\t")
    );
}

fn check_no_admission(path: &Path) {
    let replica = Replica::new(20, 4, 1);
    let mut desk = replica.window();
    replica.show(&mut desk);
    let before = sends(path);
    desk.send_typed(&crate::keys::Typed::Text("x".into()));
    assert_eq!(sends(path), before + 1, "ordinary input is traced once too");
    assert_eq!(replica.client.take_outbound().len(), 1);
    let baseline = sends(path);
    // Ready, but the actual submission refuses.
    desk.send_input(None, |_, _| false);
    assert_eq!(sends(path), baseline);
    assert_eq!(desk.input_refusals, 1);
    assert!(replica.client.take_outbound().is_empty());
    // Not ready: the submission closure is never called.
    replica
        .client
        .with_control(|control| control.connection_lost(None));
    desk.send_input(None, |_, _| panic!("offline input cannot be admitted"));
    assert_eq!(sends(path), baseline);
    assert_eq!(desk.input_refusals, 2);
    assert!(replica.client.take_outbound().is_empty());

    let (client, mut rt) = crate::test_support::input_fixture();
    rt.state.phone = Some(crate::desk::phone::Phone::default());
    rt.update(|desk, _| desk.open_phone_actions());
    assert_eq!(
        rt.state.phone_page(),
        Some(crate::desk::phone::navigation::Page::Actions)
    );
    let _ = client.take_outbound();
    for key in [rune::Key::Down, rune::Key::Up, rune::Key::Escape] {
        rt.key(crate::keys::plain(key));
    }
    crate::test_support::assert_no_typing(&client);
    assert_eq!(
        sends(path),
        baseline,
        "Actions navigation is not terminal input"
    );
}
