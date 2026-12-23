//! Retry scheduling: the widening ladder and its one `HELLO_OK` recovery.

use super::*;
#[test]
fn retries_widen_to_a_ceiling() {
    assert_eq!(backoff(0), Duration::from_secs(2));
    assert_eq!(backoff(1), Duration::from_secs(4));
    assert_eq!(backoff(3), Duration::from_secs(16));
    assert_eq!(backoff(9), RETRY_CEILING);
    assert_eq!(backoff(u32::MAX), RETRY_CEILING);
}

#[test]
fn controlled_clock_retries_a_failed_client_at_the_exact_deadline() {
    use crate::launch::Resolved;
    use phux_client_runtime::Runtime;
    use phux_client_runtime::control::{ControlOptions, Status};
    use std::sync::Arc;

    let mut desk = Desk::with_preferences(
        &Resolved::embedded(None),
        None,
        rune::prefs::Prefs::memory(),
    );
    let failed = Arc::new(Runtime::embedded(ControlOptions::default()));
    failed.with_control(|control| control.fail("connect: no answer"));
    desk.connection.client = Some(Arc::clone(&failed));
    desk.connection.status = Status::Failed;
    // Real time is already an hour beyond this fixture's deadline.
    let epoch = Instant::now()
        .checked_sub(Duration::from_secs(3600))
        .unwrap();
    desk.link.use_clock(epoch);
    let mut tx = Tx::default();
    desk.tend_link(&mut tx);
    assert_eq!(desk.link.retry_at, Some(epoch + backoff(0)));
    assert_eq!(desk.link.tries, 0);

    desk.set_clock(2.0 - 1e-9);
    desk.tend_link(&mut tx);
    assert!(Arc::ptr_eq(
        desk.connection.client.as_ref().unwrap(),
        &failed
    ));
    assert_eq!(desk.link.tries, 0);

    desk.set_clock(2.0);
    desk.tend_link(&mut tx);
    assert!(desk.connection.client.is_none());
    assert_eq!(desk.link.retry_at, None);
    assert_eq!(desk.link.tries, 1);
}

#[test]
fn a_phone_in_front_cuts_the_backoff_short_early_in_an_outage() {
    use crate::test_support::terminal::Replica;
    use phux_client_runtime::control::Status;

    let hurried = |phone: bool, focused: bool, down: Duration| {
        let replica = Replica::new(80, 24, 1);
        let mut desk = replica.window().with_phone(phone);
        desk.focused = focused;
        desk.connection.status = Status::Connecting;
        desk.link.down_for(down);
        desk.tend_link(&mut Tx::default());
        desk.link.hurried.is_some()
    };
    assert!(hurried(true, true, Duration::from_secs(2)));
    assert!(
        !hurried(true, false, Duration::from_secs(2)),
        "in the background"
    );
    assert!(
        !hurried(false, true, Duration::from_secs(2)),
        "a desktop window"
    );
    assert!(
        !hurried(true, true, HURRY_FOR),
        "a long outage keeps the ladder"
    );
}

#[test]
fn a_phone_animation_keeps_one_anchored_hurry_wake() {
    use crate::test_support::terminal::Replica;
    use phux_client_runtime::control::Status;

    struct Probe {
        desk: Desk,
        polls: u32,
        nudges: Vec<f64>,
    }

    fn view(_: &Probe, _: &mut rune::Cx<Probe>) -> rune::El {
        rune::el()
    }

    let replica = Replica::new(80, 24, 1);
    let mut desk = replica.window().with_phone(true);
    desk.focused = true;
    desk.connection.status = Status::Connecting;
    let epoch = Instant::now()
        .checked_sub(Duration::from_secs(3600))
        .unwrap();
    desk.link.use_clock(epoch);
    desk.link.down_for(Duration::from_secs(2));
    let mut rt = crate::test_support::runtime(
        Probe {
            desk,
            polls: 0,
            nudges: Vec::new(),
        },
        view,
        crate::test_support::PHONE,
        rune::Env::new(true, 1.0),
    );
    rt.poll = Some(|probe: &mut Probe, clock, tx: &mut Tx| {
        probe.desk.link.set_clock(clock);
        let before = probe.desk.link.hurried;
        probe.desk.hurry_phone(tx);
        if probe.desk.link.hurried != before {
            probe.nudges.push(clock);
        }
        probe.polls += 1;
        false
    });
    rt.frame(0.0);
    assert_eq!(rt.state.polls, 1);
    assert_eq!(rt.state.nudges.len(), 1);
    assert!(rt.state.nudges[0].abs() < 1e-9);
    let due = rt.wake_deadline().expect("the hurry wake is armed");
    assert!((due - HURRY_EVERY.as_secs_f64()).abs() < 1e-9, "{due}");

    // Display-rate animation frames must move the one deadline, not append
    // one per frame and not slide it forward with each poll.
    for _ in 0..59 {
        rt.frame(1.0 / 60.0);
        let due = rt.wake_deadline().expect("still armed");
        assert!(
            (due - HURRY_EVERY.as_secs_f64()).abs() < 1e-9,
            "the hurry wake slid during animation: {due}"
        );
    }

    // Crossing the boundary nudges once and moves the one key to the next
    // boundary, not one second from the last animation frame. The jump over
    // many animation frames costs the timer wake plus the final poll, not a
    // poll per frame.
    let before = rt.state.polls;
    rt.frame(0.5);
    assert_eq!(rt.state.nudges.len(), 2, "{:?}", rt.state.nudges);
    assert!(
        rt.state.polls - before <= 3,
        "animation frames accumulated wakes: {} polls",
        rt.state.polls - before
    );
    let due = rt.wake_deadline().expect("the next hurry is armed");
    assert!(
        (2.0 - 1e-9..=2.0 + 1.0 / 60.0 + 1e-9).contains(&due),
        "the wake was not anchored to the next boundary: {due}"
    );

    // Once frames stop, the next boundary fires one wake and one end-of-step
    // poll rather than one poll for every earlier animation frame.
    let before = rt.state.polls;
    rt.frame(1.0);
    assert_eq!(rt.state.nudges.len(), 3, "{:?}", rt.state.nudges);
    assert!(
        rt.state.polls - before <= 3,
        "accumulated wakes fired {} polls: {:?}",
        rt.state.polls - before,
        rt.state.nudges
    );
}

/// The banner rises in and fades out on the window's clock, a
/// background reconnect's or not, while the terminal under it never
/// moves: it only dims while it can't update, and comes back.
#[test]
fn reconnect_feedback_fades_in_and_out_without_moving_the_terminal() {
    use crate::test_support::{drive, live, terminal::Replica};
    use phux_client_runtime::control::Status;

    for (phone, size) in [(false, (1100.0, 720.0)), (true, (393.0, 852.0))] {
        for reduced in [false, true] {
            let replica = Replica::new(80, 24, 1);
            let mut desk = replica.window().with_phone(phone);
            replica.show(&mut desk);
            let mut rt = live::live(desk, size, rune::Env::new(true, 1.0));
            rt.set_system_reduced_motion(reduced);
            drive::settle_layout(&mut rt);
            let key = crate::ui::element_keys::pane_card(&replica.terminal);
            let pane = drive::rect(&rt, &key);
            let steady = |rt: &rune::Runtime<Desk>| {
                let (rect, opacity) = rt.presented(&key).expect("the terminal");
                assert_eq!(rect, pane, "phone={phone}, reduced={reduced}");
                let least = crate::ui::tokens::OFFLINE_OPACITY - 1e-3;
                assert!(opacity >= least, "dimmed, never gone: {opacity}");
            };
            rt.update(|d, tx| {
                d.connection.status = Status::Connecting;
                d.tend_link(tx);
            });
            rt.frame(drive::TICK);
            assert!(rt.find("reconnect-banner").is_none(), "a blip says nothing");

            rt.update(|d, tx| {
                d.link.down_for(BANNER_AFTER);
                assert!(d.tend_link(tx));
            });
            rt.frame(drive::TICK);
            let first = rt.presented("reconnect-feedback").expect("the warning").1;
            assert_eq!(first < 1.0, !reduced, "it fades in: {first}");
            steady(&rt);
            for _ in 0..30 {
                rt.frame(drive::TICK);
                steady(&rt);
            }
            let shown = rt.presented("reconnect-feedback").expect("shown").1;
            assert!((shown - 1.0).abs() < 1e-3, "{shown}");

            rt.update(|d, tx| {
                d.connection.status = Status::Attached;
                assert!(d.tend_link(tx));
            });
            rt.frame(drive::TICK);
            rt.frame(drive::TICK);
            let going = rt.presented("reconnect-feedback").map_or(0.0, |(_, o)| o);
            assert!(going < 1.0, "it fades out where it is: {going}");
            steady(&rt);
            for _ in 0..30 {
                rt.frame(drive::TICK);
                steady(&rt);
            }
            rt.update(|d, tx| {
                d.tend_link(tx);
            });
            rt.frame(drive::TICK);
            assert!(rt.presented("reconnect-feedback").is_none(), "then gone");
            let (_, back) = rt.presented(&key).expect("the terminal");
            assert!((back - 1.0).abs() < 1e-3, "back at full: {back}");
        }
    }
}

// ----- HELLO_OK recovery ---------------------------------------------
//
// A replacement client that hears `HELLO_OK` and then dies before its
// first attach earns one prompt retry instead of the widened wait; the
// ladder still widens for a server that only ever answers HELLO.

use std::sync::Arc;

use phux_client_runtime::control::{ControlOptions, ControlPlane, Status};
use phux_client_runtime::{Client, Runtime};
use phux_protocol::wire::frame::{Command, CommandValue, FrameKind};
use phux_protocol::wire::info::SessionSnapshot;

use crate::desk::link::tests::desk;
use crate::wire_fixture;

fn hello_frame() -> FrameKind {
    phux_wire_fixtures::HelloOk::new([1; 16], phux_wire_fixtures::l3_caps()).build()
}

/// A fresh client that opened, heard `HELLO_OK`, and then failed.
fn failed_after_hello(error: &str) -> Arc<Client> {
    let client = Arc::new(Runtime::embedded(ControlOptions::default()));
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client.feed(hello_frame()).expect("HELLO_OK");
    client.with_control(|control| control.fail(error));
    client
}

/// A fresh client that failed before any `HELLO_OK`.
fn failed_before_hello(error: &str) -> Arc<Client> {
    let client = Arc::new(Runtime::embedded(ControlOptions::default()));
    client.with_control(|control| control.fail(error));
    client
}

/// A client that attached once (its topology landed) and then failed:
/// the stale runtime a terminal failure preserves `server` on.
fn failed_after_attach(error: &str) -> Arc<Client> {
    use phux_protocol::ids::{ResourceId, SessionId, WindowId};

    let client = Arc::new(Runtime::embedded(ControlOptions::default()));
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client.feed(hello_frame()).expect("HELLO_OK");
    let sent = wire_fixture::outbound(&client);
    let request =
        wire_fixture::request(&sent, |command| matches!(command, Command::GetState { .. }))
            .expect("the browsing GET_STATE");
    wire_fixture::answer(
        &client,
        request,
        CommandValue::State(SessionSnapshot::new(
            SessionId::new(1),
            WindowId::new(1),
            ResourceId::local(1),
        )),
    );
    client.with_control(|control| control.fail(error));
    client
}

/// A window on the controlled clock whose client has already failed,
/// `tries` automatic attempts into the outage.
fn window(client: Arc<Client>, tries: u32) -> (Desk, Instant) {
    let mut desk = desk();
    desk.connection.client = Some(client);
    desk.connection.status = Status::Failed;
    desk.link.tries = tries;
    // Real time is already an hour beyond this fixture's deadline.
    let epoch = Instant::now()
        .checked_sub(Duration::from_secs(3600))
        .unwrap();
    desk.link.use_clock(epoch);
    (desk, epoch)
}

#[test]
fn hello_ok_before_the_deadline_earns_one_prompt_retry() {
    let client = failed_after_hello("connect: no answer within the initial budget");
    assert!(
        client.with_control(|control| !control.attached_once() && control.server().is_some()),
        "this replacement client heard HELLO_OK before its first attach"
    );
    let failed = Arc::clone(&client);
    let (mut desk, epoch) = window(client, 3);
    let mut tx = Tx::default();
    desk.tend_link(&mut tx);
    assert_eq!(
        desk.link.retry_at,
        Some(epoch + Duration::from_secs(2)),
        "HELLO_OK before the deadline recovers in 2 s, not backoff(3) = 16 s"
    );
    assert_eq!(desk.link.tries, 0, "the one recovery resets the ladder");

    desk.set_clock(2.0 - 1e-9);
    desk.tend_link(&mut tx);
    assert_eq!(desk.link.tries, 0, "not before the deadline");
    assert!(Arc::ptr_eq(
        desk.connection
            .client
            .as_ref()
            .expect("still the failed one"),
        &failed
    ));
    desk.set_clock(2.0);
    desk.tend_link(&mut tx);
    assert!(
        !Arc::ptr_eq(
            desk.connection.client.as_ref().expect("a replacement dial"),
            &failed
        ),
        "the failed client was replaced"
    );
    assert_eq!(desk.link.retry_at, None);
    assert_eq!(desk.link.tries, 1);
}

#[test]
fn a_pre_hello_failure_keeps_the_widened_wait() {
    let client = failed_before_hello("connect: no answer");
    assert!(client.server().is_none(), "no HELLO_OK on this client");
    let (mut desk, epoch) = window(client, 3);
    desk.tend_link(&mut Tx::default());
    assert_eq!(
        desk.link.retry_at,
        Some(epoch + Duration::from_secs(16)),
        "with no HELLO_OK, backoff(3) stands"
    );
    assert_eq!(desk.link.tries, 3);
}

#[test]
fn repeated_hello_only_failures_keep_widening() {
    // A server that answers HELLO and then hangs every attempt: the
    // first failure spends the one prompt retry, so the ladder is
    // monotonic 2 s, 4 s, 8 s from the very first attempt.
    let (mut desk, epoch) = window(failed_after_hello("connect: no answer"), 0);
    let mut tx = Tx::default();
    desk.tend_link(&mut tx);
    assert_eq!(desk.link.retry_at, Some(epoch + Duration::from_secs(2)));
    desk.set_clock(2.0);
    desk.tend_link(&mut tx);
    assert_eq!(desk.link.tries, 1);

    // The replacement also answers HELLO and dies: one recovery only.
    desk.connection.client = Some(failed_after_hello("connect: no answer"));
    desk.connection.status = Status::Failed;
    desk.tend_link(&mut tx);
    assert_eq!(
        desk.link.retry_at,
        Some(epoch + Duration::from_secs(2 + 4)),
        "the second HELLO-only failure widens to 4 s"
    );
    desk.set_clock(6.0);
    desk.tend_link(&mut tx);
    assert_eq!(desk.link.tries, 2);

    desk.connection.client = Some(failed_after_hello("connect: no answer"));
    desk.connection.status = Status::Failed;
    desk.tend_link(&mut tx);
    assert_eq!(
        desk.link.retry_at,
        Some(epoch + Duration::from_secs(6 + 8)),
        "and the third to 8 s"
    );
}

#[test]
fn fatal_refusals_stay_stuck_and_never_earn_the_recovery() {
    for error in [
        "mini refused the pairing token (unauthorized)",
        "server error VersionIncompatible: server speaks 12",
    ] {
        let (mut desk, _) = window(failed_after_hello(error), 3);
        desk.connection.error = Some(error.to_owned());
        desk.failed_with(error);
        desk.tend_link(&mut Tx::default());
        assert_eq!(desk.link.retry_at, None, "{error}");
        assert_eq!(desk.link.tries, 3, "{error}");
    }
}

#[test]
fn an_unsynced_failure_defers_until_the_poll_observes_it() {
    let (mut desk, epoch) = window(failed_after_hello("connect: no answer"), 3);
    desk.connection.status = Status::Connecting;
    let mut tx = Tx::default();
    desk.tend_link(&mut tx);
    assert_eq!(
        desk.link.retry_at, None,
        "a dead client the window has not seen fail yet never locks in 16 s"
    );
    assert_eq!(desk.link.tries, 3);

    desk.connection.status = Status::Failed;
    desk.tend_link(&mut tx);
    assert_eq!(desk.link.retry_at, Some(epoch + Duration::from_secs(2)));
    assert_eq!(desk.link.tries, 0);

    // The same deferral, then a refusal once observed: stuck, no timer.
    let refusal = "mini refused the pairing token (unauthorized)";
    let (mut desk, _) = window(failed_after_hello(refusal), 3);
    desk.connection.status = Status::Connecting;
    desk.tend_link(&mut tx);
    assert_eq!(desk.link.retry_at, None);
    desk.connection.status = Status::Failed;
    desk.connection.error = Some(refusal.to_owned());
    desk.tend_link(&mut tx);
    assert_eq!(desk.link.retry_at, None, "a refusal waits for a person");
    assert_eq!(desk.link.tries, 3);
}

#[test]
fn a_previously_attached_client_cannot_earn_the_recovery() {
    let client = failed_after_attach("connect: no answer");
    assert!(
        client.with_control(|control| control.attached_once() && control.server().is_some()),
        "this runtime attached before it failed"
    );
    let (mut desk, epoch) = window(client, 3);
    desk.tend_link(&mut Tx::default());
    assert_eq!(
        desk.link.retry_at,
        Some(epoch + Duration::from_secs(16)),
        "a stale attached server is not HELLO progress on a new client"
    );
    assert_eq!(desk.link.tries, 3);
}

#[test]
fn a_fresh_outage_boundary_restores_one_hello_recovery() {
    fn spend_then_reset(boundary: impl FnOnce(&mut Desk)) {
        let (mut desk, epoch) = window(failed_after_hello("connect: no answer"), 3);
        let mut tx = Tx::default();
        desk.tend_link(&mut tx);
        assert_eq!(desk.link.retry_at, Some(epoch + Duration::from_secs(2)));

        boundary(&mut desk);
        desk.connection.client = Some(failed_after_hello("connect: no answer"));
        desk.connection.status = Status::Failed;
        desk.link.retry_at = None;
        desk.link.tries = 3;
        desk.tend_link(&mut tx);
        assert_eq!(
            desk.link.retry_at,
            Some(epoch + Duration::from_secs(2)),
            "a distinct outage gets its one prompt recovery back"
        );
    }

    spend_then_reset(|desk| {
        desk.connection.status = Status::Attached;
        desk.tend_link(&mut Tx::default());
    });
    spend_then_reset(Desk::left_server);
    spend_then_reset(Desk::reconnect);
    spend_then_reset(|desk| desk.resume_link(Some(Duration::from_secs(5))));
}
