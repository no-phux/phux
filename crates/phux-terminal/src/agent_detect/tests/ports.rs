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

/// The ports are sampled on the identity recheck only, offered once per
/// change, and a failed query is no observation.
#[test]
fn ports_are_sampled_with_the_identity_recheck_and_offered_once_per_change() {
    let mut h = Harness::unidentified();
    h.occupy(Occupancy::Vacant { pgid: 100 });
    *h.ports.borrow_mut() = Some(listening(&[]));
    h.identity_tick();
    let first = h.detector.ports.take().expect("the first sample is news");
    assert!(first.ports.is_empty());
    h.detector.ports.sent(first);

    *h.ports.borrow_mut() = Some(listening(&[5173]));
    // Between rechecks the tree is not scanned.
    h.detector.next_identify = h.now + Duration::from_secs(60);
    h.tick_no_scan();
    assert_eq!(h.detector.ports.take(), None, "no scan between rechecks");

    h.identity_tick();
    let opened = h.detector.ports.take().expect("a new port is news");
    assert_eq!(opened, listening(&[5173]));
    h.detector.ports.sent(opened);

    h.identity_tick();
    assert_eq!(h.detector.ports.take(), None, "unchanged");

    *h.ports.borrow_mut() = None;
    h.identity_tick();
    assert_eq!(h.detector.ports.take(), None, "no answer is not a change");
}
