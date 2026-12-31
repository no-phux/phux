use std::net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU16, Ordering};

use phux_client_runtime::Client;
use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExtSet};
use phux_protocol::wire::frame::{FrameKind, RESOURCE_PORTS_KEY, Scope};
use rune::{Runtime, Tx};

use super::super::Open;
use super::*;
use crate::test_support::terminal::Replica;

/// A window on `mini`, whose server forwards ports.
fn window() -> (Runtime<Desk>, std::sync::Arc<Client>) {
    let replica = Replica::with_capabilities(
        20,
        4,
        1,
        phux_wire_fixtures::l3_caps()
            .with_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::ForwardTcp])),
    );
    let client = replica.client.clone();
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(replica.client);
    desk.machines.current = Some("mini".to_owned());
    let rt = crate::test_support::app(desk, (800.0, 600.0), 1.0);
    (rt, client)
}

fn pane() -> ResourceId {
    ResourceId::local(1)
}

/// A port below the ephemeral range that nothing here answers on, another one with each call.
///
/// It is asked, not bound: a program that another test starts at that moment holds a copy of each
/// open listener until it runs, so a port bound here could still be taken right after it is dropped.
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    // Tests that run beside each other have process ids beside each other.
    let first = 20_000 + u16::try_from(std::process::id() % 600).unwrap() * 20;
    (0..2_000)
        .map(|_| first + NEXT.fetch_add(1, Ordering::Relaxed))
        .find(|port| {
            TcpStream::connect((Ipv4Addr::LOCALHOST, *port)).is_err()
                && TcpStream::connect((Ipv6Addr::LOCALHOST, *port)).is_err()
        })
        .unwrap()
}

/// The pane's server says it listens on `ports`, each `(address, port)`;
/// the window hears every event that follows. True when the window changed.
fn listens(d: &mut Desk, client: &Client, tx: &mut Tx, ports: &[(&str, u16)]) -> bool {
    let entries: Vec<String> = ports
        .iter()
        .map(|(address, port)| {
            let family = if address.contains(':') {
                "ipv6"
            } else {
                "ipv4"
            };
            format!(r#"{{"port":{port},"address":"{address}","family":"{family}","pid":9}}"#)
        })
        .collect();
    let record = format!(r#"{{"ports":[{}]}}"#, entries.join(","));
    client
        .feed(FrameKind::MetadataChanged {
            scope: Scope::Resource(pane()),
            key: RESOURCE_PORTS_KEY.to_owned(),
            value: Some(record.into_bytes()),
            actor: None,
        })
        .unwrap();
    let mut changed = false;
    for event in client.take_events() {
        changed |= d.apply(client, event, tx);
    }
    changed
}

/// Open `localhost:port` from the pane, as a click does.
fn open_from_pane(d: &mut Desk, tx: &mut Tx, port: u16) {
    let open = Open::asked(&format!("http://localhost:{port}/")).unwrap();
    assert!(d.forward_then(&pane(), &open, tx), "{:?}", d.notice);
}

/// The tips up now, oldest first: `(toast id, text)`.
fn tips(d: &Desk) -> Vec<(u64, String)> {
    (d.toasts().entries().iter())
        .filter(|entry| entry.options.kind == NoticeKind::Tip)
        .map(|entry| (entry.id, entry.options.text.clone()))
        .collect()
}

/// The remote ports forwarded now.
fn forwarded(d: &Desk) -> Vec<u16> {
    d.running_forwards().iter().map(|f| f.remote.port).collect()
}

#[test]
fn each_tip_forwards_the_ports_it_named_while_two_are_up() {
    let (mut rt, client) = window();
    let [page, first, second] = std::array::from_fn(|_| free_port());
    rt.update(|d, tx| {
        open_from_pane(d, tx, page);
        listens(d, &client, tx, &[("127.0.0.1", page), ("127.0.0.1", first)]);
        let both = [
            ("127.0.0.1", page),
            ("127.0.0.1", first),
            ("127.0.0.1", second),
        ];
        listens(d, &client, tx, &both);
        let up = tips(d);
        assert_eq!(up.len(), 2, "{up:?}");
        assert!(up[1].1.contains(&format!("localhost:{second}.")), "{up:?}");
        // The older tip forwards its own port, not the newer one's.
        d.take_offer_of(up[0].0);
        assert_eq!(forwarded(d), [page, first]);
        d.take_offer_of(up[1].0);
        assert_eq!(forwarded(d), [page, first, second]);
    });
}

#[test]
fn a_taken_port_port_zero_and_a_linked_machines_pane_are_refused_in_words() {
    let (mut rt, client) = window();
    let page = free_port();
    let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let busy = held.local_addr().unwrap().port();
    rt.update(|d, tx| {
        open_from_pane(d, tx, page);
        let said = |d: &Desk| d.notice.as_ref().map(|notice| notice.text.clone()).unwrap();
        d.forward_port(&pane(), busy);
        assert!(
            said(d).starts_with(&format!("Port {busy} is in use")),
            "{}",
            said(d)
        );
        d.forward_port(&pane(), 0);
        assert!(said(d).starts_with("Port 0 isn't a port"), "{}", said(d));
        assert_eq!(forwarded(d), [page]);

        let _ = client.take_outbound();
        let satellite = ResourceId::satellite("box:2222", 1);
        d.forward_port(&satellite, busy);
        assert!(said(d).contains("linked behind mini"), "{}", said(d));
        // Never followed: nothing subscribed, nothing known, nothing offered.
        let subscribed = client.take_outbound().iter().any(|bytes| {
            matches!(
                phux_wire_fixtures::decode_one(bytes),
                FrameKind::SubscribeMetadata { scope: Scope::Resource(id), .. } if id == satellite
            )
        });
        assert!(!subscribed, "a satellite pane's ports were followed");
        assert_eq!(client.listening_ports(&satellite), None);
        assert!(!d.ports_changed(&satellite));
    });
}
