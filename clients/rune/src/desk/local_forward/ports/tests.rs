#![allow(clippy::unwrap_used, reason = "test assertions")]

use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
use std::sync::atomic::{AtomicU16, Ordering};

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

/// The next candidate port, below the range offers skip; each test process
/// starts at its own place in it, so parallel runs rarely meet.
static NEXT: AtomicU16 = AtomicU16::new(0);

/// A port below the ephemeral range, held on both loopbacks until the
/// returned listeners drop, so nothing else takes it before the test lets
/// a forward bind it.
fn reserved() -> (u16, Vec<TcpListener>) {
    const FROM: u16 = 20_000;
    const SPAN: u16 = 12_000;
    let start = u16::try_from(std::process::id() % u32::from(SPAN)).unwrap();
    for _ in 0..SPAN {
        let port = FROM + (start + NEXT.fetch_add(1, Ordering::Relaxed)) % SPAN;
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, port));
        let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, port));
        if let (Ok(v4), Ok(v6)) = (v4, v6) {
            return (port, vec![v4, v6]);
        }
    }
    panic!("no free port below the ephemeral range");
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

fn titles(items: &[Item]) -> Vec<String> {
    items.iter().map(|item| item.title.clone()).collect()
}

/// The remote ports forwarded now.
fn forwarded(d: &Desk) -> Vec<u16> {
    d.running_forwards().iter().map(|f| f.remote.port).collect()
}

#[test]
fn a_second_port_the_pane_serves_is_offered_once_and_forwarded_when_asked() {
    let (mut rt, client) = window();
    let (page, page_held) = reserved();
    let (api, api_held) = reserved();
    drop(page_held);
    rt.update(|d, tx| {
        open_from_pane(d, tx, page);
        // Out of the server's `localhost` reach, and a port-0 bind's: not
        // offered.
        let record = [
            ("127.0.0.1", page),
            ("0.0.0.0", api),
            ("::", api),
            ("192.168.1.4", 9),
            ("127.0.0.1", 41234),
        ];
        assert!(listens(d, &client, tx, &record));
        let offered = tips(d);
        assert_eq!(offered.len(), 1, "{offered:?}");
        assert!(
            offered[0]
                .1
                .contains(&format!("also listens on localhost:{api}.")),
            "{offered:?}"
        );
        assert_eq!(
            titles(&d.port_offer_items()),
            [format!(
                "Forward localhost:{api} from {}",
                d.pane_name(&pane())
            )]
        );
        // Nothing went unasked, and the same list again offers nothing new.
        assert_eq!(forwarded(d), [page]);
        listens(d, &client, tx, &record);
        assert_eq!(tips(d).len(), 1);

        drop(api_held);
        d.take_offer_of(offered[0].0);
        let forwards = d.running_forwards();
        assert_eq!(forwarded(d), [page, api]);
        // A page calls the port by number, so it is forwarded on that one.
        assert_eq!(forwards[1].local.port(), api);
        assert!(d.port_offer_items().is_empty(), "nothing left to offer");
    });
    assert_eq!(
        rt.take_url_requests(),
        [format!("http://localhost:{page}/")]
    );
}

#[test]
fn each_tip_forwards_the_ports_it_named_while_two_are_up() {
    let (mut rt, client) = window();
    let (page, page_held) = reserved();
    let (first, first_held) = reserved();
    let (second, second_held) = reserved();
    drop((page_held, first_held, second_held));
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
fn a_forward_whose_port_the_pane_stopped_serving_is_marked_and_redrawn() {
    let (mut rt, client) = window();
    let (page, held) = reserved();
    drop(held);
    rt.update(|d, tx| {
        open_from_pane(d, tx, page);
        let row = |d: &Desk| titles(&d.forward_items()).remove(0);
        assert!(!row(d).contains("nothing listening"), "unknown is unmarked");
        assert!(listens(d, &client, tx, &[("127.0.0.1", page)]));
        assert!(!row(d).contains("nothing listening"));
        // No tip, but the row changes: the window redraws.
        assert!(listens(d, &client, tx, &[]));
        assert!(
            row(d).ends_with(" (nothing listening there now)"),
            "{}",
            row(d)
        );
        assert_eq!(forwarded(d), [page], "marked, not stopped");
        // The dev server came back.
        listens(d, &client, tx, &[("::1", page)]);
        assert!(!row(d).contains("nothing listening"));
    });
}

#[test]
fn stopping_the_last_forward_from_a_pane_unfollows_its_ports() {
    let (mut rt, client) = window();
    let (page, held) = reserved();
    drop(held);
    rt.update(|d, tx| {
        open_from_pane(d, tx, page);
        listens(d, &client, tx, &[("127.0.0.1", page), ("127.0.0.1", 3001)]);
        assert!(client.listening_ports(&pane()).is_some());
        d.stop_forward(None);
        assert_eq!(client.listening_ports(&pane()), None, "unfollowed");
        assert!(!listens(d, &client, tx, &[("127.0.0.1", 3001)]));
        assert!(d.port_offer_items().is_empty());
    });
}

#[test]
fn a_taken_port_port_zero_and_a_linked_machines_pane_are_refused_in_words() {
    let (mut rt, client) = window();
    let (page, held) = reserved();
    drop(held);
    let (busy, _busy_held) = reserved();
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
