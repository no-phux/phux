#![allow(clippy::unwrap_used, reason = "test assertions")]

use std::net::{Ipv4Addr, TcpListener};

use phux_client_runtime::Client;
use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExtSet};
use phux_protocol::wire::frame::{FrameKind, RESOURCE_PORTS_KEY, Scope};
use rune::{Env, Runtime, Tx};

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
    let rt =
        crate::test_support::runtime(desk, crate::ui::view, (800.0, 600.0), Env::new(true, 1.0));
    (rt, client)
}

fn pane() -> ResourceId {
    ResourceId::local(1)
}

/// A port no program here listens on, as the system just handed it out.
fn unused_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// The pane's server says it listens on `ports`, each `(address, port)`;
/// the window hears every event that follows.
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

fn tips(d: &Desk) -> Vec<String> {
    (d.toasts().entries().iter())
        .filter(|entry| entry.options.kind == NoticeKind::Tip)
        .map(|entry| entry.options.text.clone())
        .collect()
}

fn titles(items: &[Item]) -> Vec<String> {
    items.iter().map(|item| item.title.clone()).collect()
}

#[test]
fn a_second_port_the_pane_serves_is_offered_once_and_forwarded_when_asked() {
    let (mut rt, client) = window();
    let (page, api) = (unused_port(), unused_port());
    rt.update(|d, tx| {
        open_from_pane(d, tx, page);
        // Its own port is forwarded; a port bound to another address is out
        // of the server's `localhost` reach.
        let record = [
            ("127.0.0.1", page),
            ("0.0.0.0", api),
            ("::", api),
            ("192.168.1.4", 9),
        ];
        assert!(listens(d, &client, tx, &record));
        let offered = tips(d);
        assert_eq!(offered.len(), 1, "{offered:?}");
        assert!(
            offered[0].contains(&format!("also listens on localhost:{api}.")),
            "{offered:?}"
        );
        assert!(!offered[0].contains(&page.to_string()), "{offered:?}");
        assert_eq!(
            titles(&d.port_offer_items()),
            [format!(
                "Forward localhost:{api} from {}",
                d.pane_name(&pane())
            )]
        );
        // Nothing went unasked, and the same list again offers nothing new.
        let forwarded = || d.connection.forwards.running.as_ref().unwrap().list();
        assert_eq!(forwarded().len(), 1);
        assert!(!listens(d, &client, tx, &record));
        assert_eq!(tips(d).len(), 1);

        let tip = (d.toasts().entries().iter())
            .find(|entry| entry.options.kind == NoticeKind::Tip)
            .map(|entry| entry.id)
            .unwrap();
        d.take_offer_of(tip);
        let forwards = d.connection.forwards.running.as_ref().unwrap().list();
        assert_eq!(forwards.len(), 2);
        // A page calls the port by number, so it is forwarded on that one.
        assert_eq!(forwards[1].local.port(), api);
        assert_eq!(forwards[1].remote.port, api);
        assert!(d.port_offer_items().is_empty(), "nothing left to offer");
    });
    assert_eq!(
        rt.take_url_requests(),
        [format!("http://localhost:{page}/")]
    );
}

#[test]
fn a_forward_whose_port_the_pane_stopped_serving_is_marked_not_stopped() {
    let (mut rt, client) = window();
    let page = unused_port();
    rt.update(|d, tx| {
        open_from_pane(d, tx, page);
        let row = |d: &Desk| titles(&d.forward_items()).remove(0);
        assert!(!row(d).contains("nothing listening"), "unknown is unmarked");
        listens(d, &client, tx, &[("127.0.0.1", page)]);
        assert!(!row(d).contains("nothing listening"));
        listens(d, &client, tx, &[]);
        assert!(
            row(d).ends_with(" (nothing listening there now)"),
            "{}",
            row(d)
        );
        assert_eq!(
            d.connection.forwards.running.as_ref().unwrap().list().len(),
            1
        );
        // The dev server came back.
        listens(d, &client, tx, &[("::1", page)]);
        assert!(!row(d).contains("nothing listening"));
    });
}

#[test]
fn a_taken_port_and_a_linked_machines_pane_are_refused_in_words() {
    let (mut rt, client) = window();
    let page = unused_port();
    let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let busy = taken.local_addr().unwrap().port();
    rt.update(|d, tx| {
        open_from_pane(d, tx, page);
        listens(d, &client, tx, &[("127.0.0.1", page), ("127.0.0.1", busy)]);
        d.forward_port(&pane(), busy);
        let said = d.notice.as_ref().map(|notice| notice.text.clone()).unwrap();
        assert!(
            said.starts_with(&format!("Port {busy} is in use")),
            "{said}"
        );
        assert_eq!(
            d.connection.forwards.running.as_ref().unwrap().list().len(),
            1
        );

        let satellite = ResourceId::satellite("box:2222", 1);
        d.forward_port(&satellite, busy);
        let said = d.notice.as_ref().map(|notice| notice.text.clone()).unwrap();
        assert!(said.contains("linked behind mini"), "{said}");
        // A satellite pane's ports are never followed, so never offered.
        assert!(!d.ports_changed(&satellite));
    });
}
