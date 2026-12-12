//! Retirement and honest states: disconnect, replacement client, a new
//! incarnation or machine, mid-flight navigation, opt-out, and old servers.

use std::time::{Duration, Instant};

use super::*;

/// The launch's own poll at a time past its one budget.
fn past_deadline(rt: &mut Runtime<Desk>) {
    rt.update(|d, tx| {
        crate::features::opencode::launch::poll(d, Instant::now() + Duration::from_secs(16), tx);
    });
}

#[test]
fn a_disconnect_replaces_a_pending_launch_with_unknown_and_never_replays() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    let request = start_new(&mut rt, "/work/opencode", true);
    assert!(request > 0);

    client(&rt).with_control(|control| {
        control.connection_lost(Some("the transport dropped".into()));
    });
    rt.update(|d, _| {
        crate::features::before_poll(d);
    });
    assert_eq!(
        status(&rt),
        Some("OpenCode may have started. Check Sessions before trying again.")
    );
    assert!(
        native_requests(&drain(&rt)).is_empty(),
        "the launch is retired, not resent"
    );
}

#[test]
fn a_new_incarnation_or_machine_retires_the_pending_launch() {
    for change in ["machine", "incarnation", "epoch"] {
        let replica = server();
        let (replica, mut rt) = desktop(replica, None);
        graph(&replica, "/work/opencode", &[]);
        settle(&mut rt);
        let request = start_new(&mut rt, "/work/opencode", true);
        assert!(request > 0);
        match change {
            "machine" => rt.update(|d, _| d.machines.current = Some("elsewhere".into())),
            // Same incarnation, new attach: the epoch the request was sent
            // under is gone even though the server did not restart.
            "epoch" => replica.replace_server(1),
            _ => replica.replace_server(2),
        }
        settle(&mut rt);
        rt.update(|d, _| {
            crate::features::before_poll(d);
        });
        assert_eq!(
            status(&rt),
            Some("OpenCode may have started. Check Sessions before trying again."),
            "change: {change}"
        );
        assert!(native_requests(&drain(&rt)).is_empty());
    }
}

#[test]
fn a_stale_client_is_retired_without_borrowing_the_successor() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    let _ = start_new(&mut rt, "/work/opencode", true);

    let other = server();
    rt.update(|d, _| d.connection.client = Some(other.client.clone()));
    rt.update(|d, _| {
        crate::features::before_poll(d);
    });
    assert_eq!(
        status(&rt),
        Some("OpenCode may have started. Check Sessions before trying again.")
    );
}

#[test]
fn navigating_midflight_reports_started_without_stealing_the_view() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    let request = start_new(&mut rt, "/work/opencode", true);
    rt.update(|d, _| d.focus_pane(&replica.terminal));
    answer_launch(&mut rt, request);
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);

    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert_eq!(
        status(&rt),
        Some("OpenCode started. Open it from Sessions.")
    );
}

#[test]
fn explicit_off_and_old_servers_show_no_launch_control() {
    let replica = server();
    let (_replica, rt) = desktop(replica, Some(false));
    assert!(crate::features::palette(&rt.state).iter().all(|item| {
        !matches!(&item.target, crate::palette::Target::Feature(id) if id.starts_with("opencode:"))
    }));
    assert_eq!(rt.state.features.opencode.launch.status, None);

    let off = server();
    let (_off, mut rt) = phone(off, Some(false));
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    assert!(rt.find("opencode-new-session").is_none(), "explicit off");

    let old = Replica::new(120, 40, 1);
    let (old, mut rt) = phone(old, None);
    graph(&old, "/work/opencode", &[]);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    assert!(rt.find("opencode-new-session").is_none(), "no dead control");
}

#[test]
fn unavailable_refused_and_unknown_each_say_one_honest_thing() {
    // The catalog does not offer the configured profile here.
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    let (request, _) = native_request(&rt);
    reply(&rt, request, catalog(false));
    settle(&mut rt);
    assert_eq!(
        status(&rt),
        Some("OpenCode isn't available on this computer.")
    );
    assert!(
        texts(&rt).contains("OpenCode isn't available on this computer."),
        "the sidebar's status line says it"
    );

    // The launch is refused and starts nothing.
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    let request = start_new(&mut rt, "/work/opencode", true);
    reply(
        &rt,
        request,
        CommandResult::Error {
            code: ErrorCode::PermissionDenied,
            message: "no input".into(),
        },
    );
    settle(&mut rt);
    assert_eq!(
        status(&rt),
        Some("OpenCode didn't start. Check that it is installed and signed in.")
    );

    // An uncertain reply is Unknown, never a retry.
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    let request = start_new(&mut rt, "/work/opencode", true);
    reply(
        &rt,
        request,
        CommandResult::Error {
            code: ErrorCode::InputDeliveryUnknown,
            message: "ack lost".into(),
        },
    );
    settle(&mut rt);
    assert_eq!(
        status(&rt),
        Some("OpenCode may have started. Check Sessions before trying again.")
    );
    assert!(native_requests(&drain(&rt)).is_empty());
}

#[test]
fn a_stalled_catalog_times_out_without_starting_anything() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    settle(&mut rt);
    let (request, _) = native_request(&rt);
    assert_eq!(status(&rt), Some("Checking OpenCode…"));

    past_deadline(&mut rt);
    assert_eq!(
        status(&rt),
        Some("OpenCode didn't answer the check. Try again.")
    );
    assert!(native_requests(&drain(&rt)).is_empty(), "nothing started");

    // A reply that lands after the budget is ignored, never acted on.
    reply(&rt, request, catalog(true));
    settle(&mut rt);
    assert!(native_requests(&drain(&rt)).is_empty());
    assert_eq!(
        status(&rt),
        Some("OpenCode didn't answer the check. Try again.")
    );
}

#[test]
fn a_stalled_sent_launch_is_unknown_and_never_replayed() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    let request = start_new(&mut rt, "/work/opencode", true);

    past_deadline(&mut rt);
    assert_eq!(
        status(&rt),
        Some("OpenCode may have started. Check Sessions before trying again.")
    );

    // A receipt that lands after the budget is ignored: no second launch,
    // no late auto-open, and no replay.
    answer_launch(&mut rt, request);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert!(native_requests(&drain(&rt)).is_empty());
}

#[test]
fn turning_the_timeline_off_during_the_check_starts_nothing() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    settle(&mut rt);
    let (request, _) = native_request(&rt);

    rt.update(|d, _| {
        d.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), false);
    });
    reply(&rt, request, catalog(true));
    settle(&mut rt);
    assert!(
        native_requests(&drain(&rt)).is_empty(),
        "an explicit opt-out sends no launch"
    );
    assert_eq!(
        status(&rt),
        Some("OpenCode timeline is off, so nothing started.")
    );
}
