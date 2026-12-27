use super::ports::WirePortForward;
use super::*;

#[test]
fn a_link_that_needs_nothing_forwarded_opens_as_before() {
    let remote = RemoteClient::new("quic://mini.example:7443".into(), 0, 0, None, None);
    for url in [
        "https://phux.sh/",
        "mailto:a@b.example",
        "file:///etc/hosts",
        "x",
    ] {
        assert_eq!(
            remote.open_link("local:1".into(), url.into()),
            WireLinkOpening::NotLoopback,
            "{url}"
        );
    }
    assert!(remote.list_forwards().is_empty());
}

#[test]
fn a_loopback_link_with_nowhere_to_forward_is_refused_in_words() {
    let remote = RemoteClient::new("quic://mini.example:7443".into(), 0, 0, None, None);
    let refused = |terminal: &str, url: &str| match remote.open_link(terminal.into(), url.into()) {
        WireLinkOpening::Refused { message } => message,
        other => panic!("{terminal} {url}: {other:?}"),
    };
    let link = "http://localhost:5173/";
    assert_eq!(
        refused("local:1", link),
        "Not connected to mini.example, so localhost:5173 on mini.example wasn't opened here."
    );
    assert!(refused("satellite:box:1", link).contains("linked behind mini.example"));
    assert!(refused("nonsense", link).contains("pane isn't known"));
    remote.set_machine_name(Some("mini".into()));
    let sign_in = "https://id.example/?redirect_uri=http%3A%2F%2Flocalhost%3A8085%2F";
    assert_eq!(
        refused("local:1", sign_in),
        "Not connected to mini, so localhost:8085 on mini wasn't opened here."
    );
    assert!(remote.list_forwards().is_empty(), "nothing started");
    assert!(!remote.stop_forward(5173));
}

#[test]
fn the_machine_is_named_by_the_app_the_route_or_the_endpoint() {
    let remote = RemoteClient::new(
        "wss://relay.example/ws?token=s3cret".into(),
        0,
        0,
        None,
        None,
    );
    assert_eq!(remote.machine_name(), "relay.example");
    remote.set_relay_route(Some("home.route.example".into()));
    assert_eq!(remote.machine_name(), "home.route.example");
    remote.set_machine_name(Some("home".into()));
    assert_eq!(remote.machine_name(), "home");
    remote.set_machine_name(Some(" ".into()));
    assert_eq!(remote.machine_name(), "home.route.example");
    let v6 = RemoteClient::new("quic://[::1]:7443".into(), 0, 0, None, None);
    assert_eq!(v6.machine_name(), "[::1]");
}

/// A port below the ephemeral range offers skip, held on both loopbacks
/// until the returned listeners drop, so nothing else takes it before the
/// test lets a forward bind it. Tests run in processes with neighbouring ids:
/// each looks in sixteen ports of its own first.
fn reserved() -> (u16, Vec<std::net::TcpListener>) {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT: AtomicU16 = AtomicU16::new(0);
    const FROM: u16 = 20_000;
    const SPAN: u16 = 12_000;
    let start = u16::try_from(std::process::id() * 16 % u32::from(SPAN)).unwrap();
    for _ in 0..SPAN {
        let port = FROM + (start + NEXT.fetch_add(1, Ordering::Relaxed)) % SPAN;
        let v4 = std::net::TcpListener::bind(("127.0.0.1", port));
        let v6 = std::net::TcpListener::bind(("::1", port));
        if let (Ok(v4), Ok(v6)) = (v4, v6) {
            return (port, vec![v4, v6]);
        }
    }
    panic!("no free port below the ephemeral range");
}

/// The pane's server says it listens on `ports`, each `(address, port)`.
fn listens(remote: &RemoteClient, ports: &[(&str, u16)]) {
    use phux_protocol::wire::frame::{FrameKind, RESOURCE_PORTS_KEY, Scope};
    let entries: Vec<String> = ports
        .iter()
        .map(|(address, port)| {
            format!(r#"{{"port":{port},"address":"{address}","family":"ipv4","pid":9}}"#)
        })
        .collect();
    let record = format!(r#"{{"ports":[{}]}}"#, entries.join(","));
    let client = remote.runtime_client().unwrap();
    client
        .feed(FrameKind::MetadataChanged {
            scope: Scope::Resource(ResourceId::local(1)),
            key: RESOURCE_PORTS_KEY.to_owned(),
            value: Some(record.into_bytes()),
            actor: None,
        })
        .unwrap();
}

#[test]
fn a_second_port_the_pane_serves_is_offered_once_and_forwarded_on_its_number() {
    use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExtSet};

    let remote = super::super::test_support::remote_greeted(
        &[(1, Vec::new())],
        ServerFeatureExtSet::with(&[ServerFeatureExt::ForwardTcp]),
    );
    remote.set_machine_name(Some("mini".into()));
    let terminal = "local:1".to_owned();
    assert_eq!(remote.port_offer(terminal.clone()), None, "not followed");

    let (page, page_held) = reserved();
    let (api, api_held) = reserved();
    let (later, later_held) = reserved();
    drop(page_held);
    let opened = remote.open_link(terminal.clone(), format!("http://localhost:{page}/"));
    assert_eq!(
        opened,
        WireLinkOpening::Open {
            url: format!("http://localhost:{page}/")
        }
    );
    // Forwarding followed the pane's ports; its server now lists them. Out
    // of the server's `localhost` reach, and a port-0 bind's: not offered.
    listens(
        &remote,
        &[
            ("127.0.0.1", page),
            ("0.0.0.0", api),
            ("192.168.1.4", 9),
            ("127.0.0.1", 41234),
        ],
    );
    let offer = remote.port_offer(terminal.clone()).unwrap();
    assert_eq!(offer.ports, [api]);
    assert!(
        offer
            .message
            .contains(&format!("on mini also listens on localhost:{api}.")),
        "{offer:?}"
    );
    assert_eq!(remote.port_offer(terminal.clone()), None, "offered once");
    listens(
        &remote,
        &[("127.0.0.1", page), ("0.0.0.0", api), ("127.0.0.1", later)],
    );
    assert_eq!(remote.port_offer(terminal.clone()).unwrap().ports, [later]);
    assert_eq!(remote.list_forwards().len(), 1, "nothing forwarded unasked");

    drop((api_held, later_held));
    assert_eq!(
        remote.forward_port(terminal.clone(), api),
        WirePortForward::Forwarded { local_port: api }
    );
    assert!(matches!(
        remote.forward_port(terminal.clone(), 0),
        WirePortForward::Refused { message } if message.starts_with("Port 0")
    ));
    assert!(matches!(
        remote.forward_port("satellite:box:1".into(), later),
        WirePortForward::Refused { message } if message.contains("linked behind mini")
    ));
    let client = remote.runtime_client().unwrap();
    assert_eq!(
        client.listening_ports(&ResourceId::satellite("box", 1)),
        None
    );

    // The last forward from the pane stopped: its ports are unfollowed.
    remote.stop_all_forwards();
    assert_eq!(client.listening_ports(&ResourceId::local(1)), None);
    assert_eq!(remote.port_offer(terminal), None);
    remote.stop_connection();
}

#[test]
fn the_offerable_ports_follow_what_the_pane_serves_after_the_tip() {
    use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExtSet};

    let remote = super::super::test_support::remote_greeted(
        &[(1, Vec::new())],
        ServerFeatureExtSet::with(&[ServerFeatureExt::ForwardTcp]),
    );
    let terminal = "local:1".to_owned();
    assert!(
        remote.offerable_ports(terminal.clone()).is_empty(),
        "no forward"
    );
    assert!(remote.offerable_ports("nonsense".into()).is_empty());

    let (page, page_held) = reserved();
    let (api, api_held) = reserved();
    drop(page_held);
    let opened = remote.open_link(terminal.clone(), format!("http://localhost:{page}/"));
    assert!(matches!(opened, WireLinkOpening::Open { .. }), "{opened:?}");
    listens(&remote, &[("127.0.0.1", page), ("0.0.0.0", api)]);
    assert_eq!(remote.port_offer(terminal.clone()).unwrap().ports, [api]);
    assert_eq!(
        remote.offerable_ports(terminal.clone()),
        [api],
        "still offerable"
    );

    // A restarted API server: gone from the list, then back, though the tip
    // that named it is not shown again.
    listens(&remote, &[("127.0.0.1", page)]);
    assert!(remote.offerable_ports(terminal.clone()).is_empty());
    listens(&remote, &[("127.0.0.1", page), ("0.0.0.0", api)]);
    assert_eq!(remote.offerable_ports(terminal.clone()), [api]);
    assert_eq!(remote.port_offer(terminal.clone()), None);

    drop(api_held);
    assert_eq!(
        remote.forward_port(terminal.clone(), api),
        WirePortForward::Forwarded { local_port: api }
    );
    assert!(
        remote.offerable_ports(terminal.clone()).is_empty(),
        "reached"
    );
    remote.stop_all_forwards();
    assert!(remote.offerable_ports(terminal).is_empty(), "unfollowed");
    remote.stop_connection();
}
