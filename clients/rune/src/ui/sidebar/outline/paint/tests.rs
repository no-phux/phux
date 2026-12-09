//! Another machine's heading says where its listing stands: paused says
//! paused, never "Loading…" forever, and a first listing says nothing
//! until it takes long enough to notice.

use crate::machines::{Glance, Host};
use crate::ui::delay::LIST_AFTER;
use crate::ui::sidebar::tests::listed;

fn host(name: &str, paused: bool) -> Host {
    Host {
        name: name.to_owned(),
        ssh: None,
        ssh_only: false,
        paused,
    }
}

fn seen(rt: &rune::Runtime<crate::desk::Desk>, key: &str) -> Option<f32> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.opacity)
}

fn play(rt: &mut rune::Runtime<crate::desk::Desk>, seconds: f64) {
    crate::test_support::play(rt, seconds);
}

#[test]
fn a_paused_machine_says_so_and_how_to_list_it() {
    let mut rt = listed(true);
    rt.update(|d, _| {
        d.machines.hosts = vec![host("mini", true)];
        // A listing from before the pause is out of date.
        let build = Glance {
            name: "build".to_owned(),
            terminals: 1,
            running: 0,
        };
        d.machines.glances.insert(Some("mini".to_owned()), Ok(vec![build]));
        d.toggle_fold("host:mini", true);
    });
    play(&mut rt, 2.0);
    assert!(rt.find("host-mini").is_some());
    assert!(crate::ui::shows(&rt, "paused"), "the heading says paused");
    assert!(crate::ui::shows(&rt, "Resume to list its sessions"));
    assert!(!crate::ui::shows(&rt, "Loading"), "never loading forever");
    assert!(rt.find("glance-mini-build").is_none(), "no stale sessions");
}

#[test]
fn a_first_listing_is_quiet_until_it_takes_long_enough_to_notice() {
    let mut rt = listed(true);
    rt.update(|d, _| {
        d.machines.hosts = vec![host("mini", false)];
        d.toggle_fold("host:mini", true);
    });
    let note = "host-note-host:mini";
    play(&mut rt, LIST_AFTER - 0.05);
    assert_eq!(seen(&rt, note), Some(0.0), "its place is kept, blank");
    play(&mut rt, 0.5);
    assert!(seen(&rt, note).is_some_and(|o| o > 0.9), "then it says so");
    assert!(crate::ui::shows(&rt, "Loading…"));
}
