//! Another machine's heading says where its listing stands: paused says
//! paused, never "Loading…" forever, and a first listing says nothing
//! until it takes long enough to notice.

use crate::machines::{Glance, Host};
use crate::test_support::play;
use crate::ui::delay::LIST_AFTER;
use crate::ui::seen;
use crate::ui::sidebar::tests::listed;

fn host(name: &str, paused: bool) -> Host {
    Host {
        name: name.to_owned(),
        ssh: None,
        ssh_only: false,
        paused,
    }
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
        d.machines
            .glances
            .insert(Some("mini".to_owned()), Ok(vec![build]));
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

/// Under Reduce Motion Rune lands a delayed entrance at once when a poll
/// mounts it, as a machine's arrival does: the window times it instead.
#[test]
fn under_reduce_motion_a_first_listing_is_quiet_as_long() {
    let mut rt = listed(true);
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    rt.update(|d, tx| {
        d.machines.hosts = vec![host("mini", false)];
        d.toggle_fold("host:mini", true);
        tx.instant();
    });
    let note = "host-note-host:mini";
    let mut clock = 0.0;
    let mut most = 0.0_f32;
    for _ in 0..crate::num::sat_u32(((LIST_AFTER - 0.05) * 60.0).ceil()) {
        clock = crate::test_support::play_polled(&mut rt, clock, 1.0 / 60.0);
        most = most.max(seen(&rt, note).unwrap_or(0.0));
    }
    assert_eq!(most, 0.0, "its place is kept, blank, while short");
    assert!(seen(&rt, note).is_some(), "in its place");
    crate::test_support::play_polled(&mut rt, clock, 0.5);
    assert_eq!(seen(&rt, note), Some(1.0), "then it says so");
}

/// `VoiceOver` steps from a session into its rows: each row says how deep in
/// the outline it sits, a session's header one above its rows.
#[test]
fn rows_tell_a_screen_reader_how_deep_they_sit() {
    let rt = listed(true);
    let items: Vec<_> = (rt.elements().into_iter())
        .filter(|e| e.role == "treeitem")
        .map(|e| (e.label.unwrap_or_default(), e.level))
        .collect();
    let level = |name: &str| {
        (items.iter())
            .find(|(label, _)| label.starts_with(name))
            .and_then(|(_, level)| *level)
    };
    assert_eq!(
        level("Session work"),
        Some(1),
        "the session heads the outline"
    );
    for pane in 1..=4 {
        assert_eq!(level(&format!("pane {pane}")), Some(2), "{items:?}");
    }
}
