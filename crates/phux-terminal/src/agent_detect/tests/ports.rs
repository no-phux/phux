use phux_core::process::{ListeningPort, PortFamily, PortsRecord};

use super::*;

fn listening(ports: &[u16]) -> PortsRecord {
    PortsRecord::normalized(
        ports
            .iter()
            .map(|&port| ListeningPort {
                port,
                address: std::net::Ipv4Addr::LOCALHOST.into(),
                family: PortFamily::Ipv4,
                pid: 7,
            })
            .collect(),
    )
}

/// Take the pending sample and mark it sent, as the actor does: `None` is
/// nothing sent, `Some(None)` a sent "cannot tell".
#[allow(
    clippy::option_option,
    reason = "nothing sent is not a sent \"cannot tell\""
)]
fn send(h: &mut Harness) -> Option<Option<PortsRecord>> {
    let sample = h.detector.ports.take()?;
    h.detector.ports.sent(sample.clone());
    Some(sample)
}

/// The ports are sampled on the identity recheck only and offered once per
/// change.
#[test]
fn ports_are_sampled_with_the_identity_recheck_and_offered_once_per_change() {
    let mut h = Harness::unidentified();
    h.occupy(Occupancy::Vacant { pgid: 100 });
    *h.ports.borrow_mut() = Some(listening(&[]));
    h.identity_tick();
    assert_eq!(send(&mut h), Some(Some(listening(&[]))), "the first sample");

    *h.ports.borrow_mut() = Some(listening(&[5173]));
    // Between rechecks the tree is not scanned.
    h.detector.next_identify = h.now + Duration::from_secs(60);
    h.tick_no_scan();
    assert_eq!(send(&mut h), None, "no scan between rechecks");

    h.identity_tick();
    assert_eq!(send(&mut h), Some(Some(listening(&[5173]))), "a new port");
    h.identity_tick();
    assert_eq!(send(&mut h), None, "unchanged");
}

/// One failed query holds the list; a second in a row withdraws it rather
/// than leave it standing, and an answer brings it back.
#[test]
fn a_tree_that_stays_unreadable_withdraws_its_list() {
    let mut h = Harness::unidentified();
    h.occupy(Occupancy::Vacant { pgid: 100 });
    *h.ports.borrow_mut() = Some(listening(&[5173]));
    h.identity_tick();
    assert!(send(&mut h).is_some());

    *h.ports.borrow_mut() = None;
    h.identity_tick();
    assert_eq!(send(&mut h), None, "one miss is held");
    h.identity_tick();
    assert_eq!(send(&mut h), Some(None), "a second withdraws the list");
    h.identity_tick();
    assert_eq!(send(&mut h), None, "and says so once");

    *h.ports.borrow_mut() = Some(listening(&[5173]));
    h.identity_tick();
    assert_eq!(send(&mut h), Some(Some(listening(&[5173]))));
}
