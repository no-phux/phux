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

/// A port no program here listens on, as the system just handed it out.
fn unused_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
fn a_second_port_the_pane_serves_is_suggested_and_forwarded_on_its_number() {
    use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExtSet};
    use phux_protocol::wire::frame::{FrameKind, RESOURCE_PORTS_KEY, Scope};

    let remote = super::super::test_support::remote_greeted(
        &[(1, Vec::new())],
        ServerFeatureExtSet::with(&[ServerFeatureExt::ForwardTcp]),
    );
    remote.set_machine_name(Some("mini".into()));
    let terminal = "local:1".to_owned();
    assert_eq!(
        remote.suggested_forwards(terminal.clone()),
        None,
        "not followed"
    );

    let (page, api) = (unused_port(), unused_port());
    let opened = remote.open_link(terminal.clone(), format!("http://localhost:{page}/"));
    assert_eq!(
        opened,
        WireLinkOpening::Open {
            url: format!("http://localhost:{page}/")
        }
    );
    // Forwarding followed the pane's ports; its server now lists them.
    let record = format!(
        r#"{{"ports":[{{"port":{page},"address":"127.0.0.1","family":"ipv4","pid":9}},{{"port":{api},"address":"0.0.0.0","family":"ipv4","pid":9}},{{"port":9,"address":"192.168.1.4","family":"ipv4","pid":9}}]}}"#
    );
    let client = remote.runtime_client().unwrap();
    client
        .feed(FrameKind::MetadataChanged {
            scope: Scope::Resource(ResourceId::local(1)),
            key: RESOURCE_PORTS_KEY.to_owned(),
            value: Some(record.into_bytes()),
            actor: None,
        })
        .unwrap();
    let offer = remote.suggested_forwards(terminal.clone()).unwrap();
    assert_eq!(offer.ports, [api]);
    assert!(
        offer
            .message
            .contains(&format!("on mini also listens on localhost:{api}.")),
        "{offer:?}"
    );
    assert_eq!(remote.list_forwards().len(), 1, "nothing forwarded unasked");

    assert_eq!(
        remote.forward_port(terminal.clone(), api),
        WirePortForward::Forwarded { local_port: api }
    );
    assert_eq!(remote.suggested_forwards(terminal), None, "nothing left");
    assert!(matches!(
        remote.forward_port("satellite:box:1".into(), api),
        WirePortForward::Refused { message } if message.contains("linked behind mini")
    ));
    remote.stop_connection();
}
