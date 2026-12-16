//! The machines sheet: listings, adds, and pairing from a link.

use super::*;

#[cfg(unix)]
mod colour;

#[test]
fn a_listing_moves_the_window_only_after_an_add() {
    let host = |name: &str| Host {
        name: name.to_owned(),
        ssh: None,
        ssh_only: false,
        paused: false,
    };
    let mut list = Machines::new(None, None);
    list.hosts = vec![host("a"), host("b")];
    assert_eq!(list.take_added(1), None);
    list.before = Some(vec![host("a")]);
    list.awaited = Some(2);
    list.request = Some(Add {
        target: "me@b".to_owned(),
        name: None,
        tailnet: false,
        code: None,
    });
    // A listing from before the add finished can't speak for it.
    assert_eq!(list.take_added(1), None);
    assert_eq!(list.take_added(2).as_deref(), Some("b"));
    assert_eq!(list.take_added(2), None);
}

use crate::test_support::window as desk;

#[test]
fn hidden_machine_listings_stop_their_timer_and_refresh_on_show() {
    struct Probe {
        machines: Machines,
        seen: Vec<bool>,
    }
    let host = Some("mini".to_owned());
    let mut machines = Machines::new(None, None);
    machines.wanted.insert(host.clone());
    machines.glanced.insert(host.clone(), -GLANCE_EVERY - 1.0);
    let mut rt = rune::Runtime::new(
        Probe {
            machines,
            seen: Vec::new(),
        },
        |_, _| rune::el(),
        (100.0, 50.0),
        rune::Env::new(true, 1.0),
    );
    // Establish the window before installing the listing poll, so there is
    // no earlier refresh timer to confuse with a newly scheduled hidden one.
    rt.frame(0.0);
    rt.poll = Some(|probe, clock, tx| {
        probe.seen.push(tx.window_visible());
        probe.machines.tick_glances(clock, tx);
        false
    });
    rt.set_live_visible(false);
    assert!(rt.wake_deadline().is_some(), "hiding wakes the poll");
    rt.frame(0.0);
    assert_eq!(rt.state.seen, [false]);
    assert_eq!(
        rt.wake_deadline(),
        None,
        "hidden listings schedule no timer"
    );

    let private = tempfile::tempdir().unwrap();
    rt.update(|probe, _| {
        // A private missing executable can never reach an installed CLI.
        probe.machines.phux = Some(private.path().join("not-a-cli"));
    });
    rt.frame(0.0);
    assert!(rt.state.machines.peeking.is_empty());
    assert_eq!(rt.state.machines.glanced[&host], -GLANCE_EVERY - 1.0);
    assert_eq!(rt.wake_deadline(), None);

    rt.set_live_visible(true);
    assert!(rt.wake_deadline().is_some(), "showing wakes stale listings");
    rt.frame(0.0);
    assert_eq!(rt.state.seen, [false, false, true]);
    assert!(rt.state.machines.peeking.contains(&host));
    assert!(rt.state.machines.glanced[&host] >= 0.0);
    let due = rt.wake_deadline().expect("visible refresh timer");
    rt.set_live_visible(true);
    assert_eq!(
        rt.wake_deadline(),
        Some(due),
        "unchanged sight adds no wake"
    );
}

#[test]
fn a_slow_listing_cant_undo_a_newer_one() {
    let mut desk = desk();
    let list = |refresh, name: &str| {
        let hosts = vec![Host {
            name: name.to_owned(),
            ssh: None,
            ssh_only: false,
            paused: false,
        }];
        Done::Listed(refresh, Ok(hosts), Vec::new())
    };
    let sender = desk.machines.done.sender.clone();
    sender.send(list(2, "new")).unwrap();
    sender.send(list(1, "old")).unwrap();
    desk.pump_machines();
    assert_eq!(desk.machines.hosts[0].name, "new");
}

#[test]
fn an_add_finishing_behind_a_closed_sheet_stays_put_and_offers() {
    let mut desk = desk();
    desk.landed("mini");
    assert_eq!(desk.machines.current, None);
    assert_eq!(desk.views.fold("host:mini"), Some(false), "its group opens");
    let words = "mini is set up. Its sessions are in the sidebar.";
    assert_eq!(desk.machines.outcome, Some(Ok(words.to_owned())));
    let notice = desk.notice.as_ref().map(|notice| notice.text.as_str());
    assert_eq!(notice, Some(words));
}

/// Adding from the open sheet (Settings, Remote hosts) leaves the window on
/// its own sessions too: the new host's sessions join the sidebar, one
/// click away, and none of them is opened for you (phux-kw8z8.21).
#[test]
fn an_add_from_the_open_sheet_keeps_the_window_here() -> Result<(), String> {
    let mut desk = desk();
    desk.machines.open = true;
    desk.landed("fr-host");
    if desk.machines.current.is_some() {
        return Err(format!("the window moved to {:?}", desk.machines.current));
    }
    if !desk.machines.open || desk.views.fold("host:fr-host") != Some(false) {
        return Err("the sheet stays and the host's group opens".into());
    }
    let words = "fr-host is set up. Its sessions are in the sidebar.";
    if desk.machines.outcome != Some(Ok(words.to_owned())) {
        return Err(format!("outcome {:?}", desk.machines.outcome));
    }
    Ok(())
}

const LINK: &str = "phux://connect?quic=quic://relay.example:4433&sni=mini-route\
    &fp=abababababababababababababababababababababababababababababababab\
    &ca=sha256:abababababababababababababababababababababababababababababababab\
    #token=cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";

#[test]
fn a_bad_link_opens_machines_and_says_why() {
    let mut desk = desk();
    desk.pair_from_link("phux://connect?url=wss://mini:8787");
    assert!(desk.machines.open);
    assert!(desk.machines.adding.is_none() && desk.machines.request.is_none());
    let error = desk.machines.error.as_deref().unwrap_or_default();
    assert!(
        error.starts_with("This pairing link can't be used"),
        "{error}"
    );
}

#[test]
fn a_link_pairs_only_once_accepted() {
    let mut desk = desk();
    desk.pair_from_link(LINK);
    assert!(desk.machines.open);
    // Any page can open a link: nothing runs until the person accepts.
    assert!(desk.machines.adding.is_none() && desk.machines.request.is_none());
    let offer = desk.machines.offer.clone().expect("an offer");
    assert_eq!(offer.peer, "mini-route via quic://relay.example:4433");
    desk.decline_pairing();
    assert!(desk.machines.offer.is_none());

    desk.pair_from_link(LINK);
    desk.accept_pairing();
    assert_eq!(
        desk.machines.error.as_deref(),
        Some("Install the phux CLI to add a host.")
    );
    desk.machines.phux = Some(PathBuf::from("/nonexistent/phux"));
    desk.pair_from_link(LINK);
    desk.accept_pairing();
    assert!(desk.machines.offer.is_none());
    assert_eq!(desk.machines.adding.as_deref(), Some("Pairing mini-route…"));
    let request = desk.machines.request.clone().expect("an add");
    assert_eq!(request.target, "mini-route");
    assert_eq!(request.code.map(|code| code.0).as_deref(), Some(LINK));
    // One at a time: a second link while the first pairs waits its turn.
    desk.pair_from_link(LINK);
    desk.accept_pairing();
    assert!(
        desk.machines
            .error
            .as_deref()
            .unwrap_or_default()
            .starts_with("Another host")
    );
}

#[test]
fn a_failed_pairing_says_what_failed() {
    let failure = pairing_failure("phux: error: --code: could not enroll");
    assert!(
        failure.starts_with("Couldn't pair from that link."),
        "{failure}"
    );
    assert!(!failure.contains("phux: error"), "{failure}");
    let old = pairing_failure("phux: error: unexpected argument '--code' found");
    assert!(old.contains("phux update"), "{old}");
}

#[test]
fn ticked_machines_set_up_one_after_another_and_a_failure_stays_by_its_row() {
    use ssh::Offered;
    let mut desk = desk();
    desk.machines.phux = Some(PathBuf::from("/nonexistent/phux"));
    desk.machines.ssh.hosts = vec!["a".to_owned(), "b".to_owned()];
    desk.pick_machine("a");
    desk.pick_machine("b");
    desk.set_up_picked();
    assert!(matches!(
        desk.machines.offer_state("a"),
        Offered::Running(_)
    ));
    assert_eq!(desk.machines.offer_state("b"), Offered::Waiting);
    desk.add_ssh_host("b");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !matches!(desk.machines.offer_state("a"), Offered::Failed(_)) {
        assert!(std::time::Instant::now() < deadline, "the add never ended");
        desk.pump_machines();
    }
    // The failure starts the next one; pressing b again didn't queue it twice.
    assert!(matches!(
        desk.machines.offer_state("b"),
        Offered::Running(_)
    ));
    assert!(desk.machines.ssh.picked.is_empty());
    // Ticking a failed one again clears why, ready to retry.
    desk.pick_machine("a");
    assert_eq!(desk.machines.offer_state("a"), Offered::Pick(true));
}
