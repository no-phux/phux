//! Retirement and honest states: disconnect, replacement client, a new
//! incarnation or machine, mid-flight navigation, opt-out, and old servers.

use std::time::{Duration, Instant};

use super::*;

/// Poll after the catalog and receipt budget, before the identity grace ends.
fn past_deadline(rt: &mut Runtime<Desk>) {
    rt.update(|d, tx| {
        crate::features::opencode::launch::poll(d, Instant::now() + Duration::from_secs(16), tx);
    });
}

#[test]
fn a_confirmed_cold_launch_can_publish_its_identity_after_thirty_seconds() {
    let (replica, mut rt) = settled_desktop("/work/opencode");
    let request = start_new(&mut rt, "/work/opencode", true);
    answer_launch(&mut rt, request);
    rt.update(|d, tx| {
        crate::features::opencode::launch::poll(d, Instant::now() + Duration::from_secs(31), tx);
    });
    assert_eq!(status(&rt), Some("Starting OpenCode…"));
    assert!(native_requests(&drain(&rt)).is_empty());
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
}

#[test]
fn refreshing_topology_never_extends_the_identity_deadline() {
    let (_replica, mut rt) = settled_desktop("/work/opencode");
    let request = start_new(&mut rt, "/work/opencode", true);
    answer_launch(&mut rt, request);
    past_deadline(&mut rt);
    rt.update(|d, tx| {
        crate::features::opencode::launch::poll(d, Instant::now() + Duration::from_secs(46), tx);
    });
    assert_eq!(
        status(&rt),
        Some("OpenCode may have started. Check Sessions before trying again.")
    );
    assert!(native_requests(&drain(&rt)).is_empty());
}

#[test]
fn a_disconnect_replaces_a_pending_launch_with_unknown_and_never_replays() {
    let (_replica, mut rt) = settled_desktop("/work/opencode");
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
        let (replica, mut rt) = settled_desktop("/work/opencode");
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
        // A machine switch is a new world: its stale status never follows.
        // The same machine's new epoch keeps the no-replay warning visible.
        let expected = if change == "machine" {
            None
        } else {
            Some("OpenCode may have started. Check Sessions before trying again.")
        };
        assert_eq!(status(&rt), expected, "change: {change}");
        assert!(native_requests(&drain(&rt)).is_empty());
    }
}

#[test]
fn a_stale_client_is_retired_without_borrowing_the_successor() {
    let (_replica, mut rt) = settled_desktop("/work/opencode");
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
fn leaving_sessions_during_launch_preserves_the_phone_destination() {
    use crate::desk::phone::navigation::Page;
    for page in [None, Some(Page::Actions), Some(Page::Sessions)] {
        let (replica, mut rt, request) = start_from_sessions();
        rt.update(|d, _| d.close_phone_navigation());
        rt.update(|d, _| match page {
            Some(Page::Sessions) => d.open_phone_sessions(),
            Some(Page::Actions) => d.open_phone_actions(),
            _ => {}
        });
        assert_eq!(rt.state.phone_page(), page);
        answer_launch(&mut rt, request);
        graph(&replica, "/work/opencode", &[arrived_agent()]);
        settle(&mut rt);

        assert_eq!(rt.state.phone_page(), page);
        assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
        assert_eq!(
            status(&rt),
            Some("OpenCode started. Open it from Sessions.")
        );
    }
}

#[test]
fn searching_during_launch_keeps_the_filter_and_keyboard() {
    let (replica, mut rt, request) = start_from_sessions();
    let (x, y) = rt.find("phone-session-query").expect("Sessions search");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    rt.update(|d, tx| d.soft(&crate::desk::phone::Soft::Char('g'), tx));
    answer_launch(&mut rt, request);
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);
    let query = &rt.state.phone.as_ref().expect("phone").query;
    assert!(rt.state.phone_sessions_open() && query.focused);
    assert_eq!(query.text, "g");
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
}

#[test]
fn recovery_during_launch_does_not_give_the_new_agent_the_keyboard() {
    let (replica, mut rt) = settled_desktop("/work/opencode");
    let request = start_new(&mut rt, "/work/opencode", true);
    let choice = rt.state.view_choice();
    answer_launch(&mut rt, request);
    let other = ResourceId::local(74);
    let prior = (other.clone(), "opencode", "ses_prior");
    graph(&replica, "/work/opencode", std::slice::from_ref(&prior));
    settle(&mut rt);
    rt.update(|d, _| {
        d.connection.shown = Some(crate::desk::Shown {
            resource: other.clone(),
            view: None,
        });
    });
    graph(&replica, "/work/opencode", &[prior, arrived_agent()]);
    settle(&mut rt);
    assert_eq!(rt.state.view_choice(), choice);
    assert_eq!(
        status(&rt),
        Some("OpenCode started. Open it from Sessions.")
    );
    assert_eq!(rt.state.shown_resource(), Some(&other));
}

#[test]
fn navigating_midflight_reports_started_without_stealing_the_view() {
    let (replica, mut rt) = settled_desktop("/work/opencode");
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
    let (_replica, mut rt) = settled_desktop("/work/opencode");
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
    let (_replica, mut rt) = settled_desktop("/work/opencode");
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
    let (_replica, mut rt) = settled_desktop("/work/opencode");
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
    let (_replica, mut rt) = settled_desktop("/work/opencode");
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
    let (replica, mut rt) = settled_desktop("/work/opencode");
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
    let (_replica, mut rt) = settled_desktop("/work/opencode");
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

#[test]
fn a_timed_out_catalog_can_be_asked_again() {
    let (replica, mut rt) = settled_desktop("/work/opencode");
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    settle(&mut rt);
    let (first, _) = native_request(&rt);
    past_deadline(&mut rt);
    assert_eq!(
        status(&rt),
        Some("OpenCode didn't answer the check. Try again.")
    );

    // The explicit second New must reach the host again on the same client.
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    settle(&mut rt);
    let (second, native) = native_request(&rt);
    assert!(matches!(
        native,
        phux_protocol::native_agent::NativeRequest::ListIntegrations {}
    ));
    assert_ne!(second, first, "a distinct request");

    // A late old catalog reply cannot start the new request.
    reply(&rt, first, catalog(true));
    settle(&mut rt);
    assert!(native_requests(&drain(&rt)).is_empty());
    reply(&rt, second, catalog(true));
    settle(&mut rt);
    let (launch, native) = native_request(&rt);
    assert!(matches!(
        native,
        phux_protocol::native_agent::NativeRequest::LaunchIntegration { .. }
    ));
    answer_launch(&mut rt, launch);
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
}

#[test]
fn an_unknown_launch_can_be_checked_and_retried_without_auto_frames() {
    let (replica, mut rt) = settled_desktop("/work/opencode");
    let first = start_new(&mut rt, "/work/opencode", true);
    past_deadline(&mut rt);
    assert_eq!(
        status(&rt),
        Some("OpenCode may have started. Check Sessions before trying again.")
    );
    assert!(
        native_requests(&drain(&rt)).is_empty(),
        "no automatic retry or cancel"
    );

    // Checking Sessions and asking again gets a fresh catalog and launch.
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    settle(&mut rt);
    let (catalog_request, native) = native_request(&rt);
    assert!(matches!(
        native,
        phux_protocol::native_agent::NativeRequest::ListIntegrations {}
    ));
    reply(&rt, catalog_request, catalog(true));
    settle(&mut rt);
    let (second, native) = native_request(&rt);
    assert!(matches!(
        native,
        phux_protocol::native_agent::NativeRequest::LaunchIntegration { .. }
    ));
    assert_ne!(second, first);

    // The old launch's late success cannot settle the new pending launch.
    reply(
        &rt,
        first,
        CommandResult::OkWith(CommandValue::Json(
            serde_json::to_string(&launched()).unwrap(),
        )),
    );
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert_eq!(status(&rt), Some("Starting OpenCode…"));
    assert!(native_requests(&drain(&rt)).is_empty());

    answer_launch(&mut rt, second);
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
}

#[test]
fn an_external_optout_read_while_the_catalog_is_inflight_starts_nothing() {
    let (_replica, mut rt) = settled_desktop("/work/opencode");
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    settle(&mut rt);
    let (request, _) = native_request(&rt);

    // The file was rewritten elsewhere while the catalog read was in flight:
    // the window adopts that answer, as its next refresh would.
    rt.update(|d, _| {
        let labs = phux_config_core::LabsCfg {
            flags: std::collections::BTreeMap::from([(OPENCODE_TIMELINE.to_owned(), false)]),
        };
        d.adopt_labs(false, labs, None);
    });
    reply(&rt, request, catalog(true));
    settle(&mut rt);
    assert!(
        native_requests(&drain(&rt)).is_empty(),
        "an adopted opt-out sends no launch"
    );
    assert_eq!(
        status(&rt),
        Some("OpenCode timeline is off, so nothing started.")
    );
}
