use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::*;
use crate::control::PortFamily;

fn on(address: IpAddr, port: u16) -> ListeningPort {
    let family = if address.is_ipv4() {
        PortFamily::Ipv4
    } else {
        PortFamily::Ipv6
    };
    ListeningPort {
        port,
        address,
        family,
        pid: 1,
    }
}

fn forward(local: u16, remote: u16) -> Forward {
    Forward {
        local: SocketAddr::from((Ipv4Addr::LOCALHOST, local)),
        remote: Remote::loopback(remote),
    }
}

fn pane() -> ResourceId {
    ResourceId::local(1)
}

/// Offers for `pane()`, whose page at 5173 is forwarded on 50000 here.
fn opened() -> PortOffers {
    let mut offers = PortOffers::default();
    offers.forwarded(&pane(), 5173);
    offers
}

#[test]
fn only_ports_the_servers_localhost_dial_reaches_are_counted_once_each() {
    let listening = [
        on(Ipv4Addr::LOCALHOST.into(), 5173),
        on(Ipv6Addr::LOCALHOST.into(), 5173),
        on(Ipv4Addr::UNSPECIFIED.into(), 8080),
        on(Ipv6Addr::UNSPECIFIED.into(), 8080),
        on(Ipv4Addr::new(192, 168, 1, 4).into(), 9000),
        on(Ipv4Addr::LOCALHOST.into(), 3001),
    ];
    assert_eq!(
        reachable(&listening).into_iter().collect::<Vec<_>>(),
        [3001, 5173, 8080]
    );
}

#[test]
fn a_pane_offers_what_its_page_cannot_reach_below_the_ephemeral_range() {
    let listening = [
        on(Ipv4Addr::LOCALHOST.into(), 5173),
        on(Ipv4Addr::UNSPECIFIED.into(), 8080),
        on(Ipv4Addr::LOCALHOST.into(), 3001),
        // A test runner's port-0 bind, and an editor helper's.
        on(Ipv4Addr::LOCALHOST.into(), 41234),
        on(Ipv4Addr::LOCALHOST.into(), 58000),
    ];
    let offers = opened();
    let page = [forward(50000, 5173)];
    assert_eq!(offers.offerable(&pane(), &listening, &page), [3001, 8080]);
    // A port forwarded on its own number is reached; one forwarded on
    // another number is not, since the page calls it by number.
    let both = [
        forward(50000, 5173),
        forward(3001, 3001),
        forward(50001, 8080),
    ];
    assert_eq!(offers.offerable(&pane(), &listening, &both), [8080]);
    // Nothing from a pane no running forward came from.
    assert!(offers.offerable(&pane(), &listening, &[]).is_empty());
    let other = ResourceId::local(2);
    assert!(offers.offerable(&other, &listening, &page).is_empty());
}

#[test]
fn each_port_is_offered_once_until_its_pane_is_retired() {
    let listening = [
        on(Ipv4Addr::LOCALHOST.into(), 5173),
        on(Ipv4Addr::LOCALHOST.into(), 8080),
    ];
    let mut offers = opened();
    let page = [forward(50000, 5173)];
    assert_eq!(offers.fresh(&pane(), &listening, &page), [8080]);
    assert!(offers.fresh(&pane(), &listening, &page).is_empty());
    let more = [
        listening[0].clone(),
        listening[1].clone(),
        on(Ipv4Addr::LOCALHOST.into(), 3001),
    ];
    assert_eq!(offers.fresh(&pane(), &more, &page), [3001]);

    // An accepted port is the pane's too: stopping the page keeps it.
    offers.forwarded(&pane(), 8080);
    assert!(offers.retire(&[forward(8080, 8080)]).is_empty());
    assert_eq!(offers.origin(8080), Some(&pane()));
    assert_eq!(offers.origin(5173), None);
    // The last forward from it stopped: unfollow it, and offer afresh.
    assert_eq!(offers.retire(&[]), [pane()]);
    offers.forwarded(&pane(), 5173);
    assert_eq!(offers.fresh(&pane(), &listening, &page), [8080]);
}

#[test]
fn a_port_no_longer_listened_on_is_not_served() {
    let listening = [
        on(Ipv4Addr::LOCALHOST.into(), 5173),
        on(Ipv4Addr::new(10, 0, 0, 2).into(), 9000),
    ];
    assert!(served(&listening, 5173));
    assert!(!served(&listening, 8080));
    assert!(!served(&listening, 9000), "out of the forward's reach");
    assert!(!served(&[], 5173));
}

#[test]
fn the_offer_names_every_port() {
    assert_eq!(
        offer("vite", "mini", &[8080]),
        "vite on mini also listens on localhost:8080. A page opened here can't reach it \
         until it is forwarded."
    );
    assert_eq!(
        offer("vite", "mini", &[3001, 8080, 9229]),
        "vite on mini also listens on localhost:3001, localhost:8080 and localhost:9229. \
         A page opened here can't reach them until they are forwarded."
    );
}
