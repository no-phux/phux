use std::time::{Duration, Instant};

use opencode_kit::client::{Incoming, Request};
use opencode_kit::wire_error::{WireError, WireKind};
use phux_protocol::agent_endpoint::{EndpointAnswer, EndpointAuth, ProviderEndpoint};

use super::super::*;
use super::{agent, secret};

#[test]
fn transient_message_read_failure_schedules_retry_and_clears_on_messages() {
    let mut live = Live::default();
    let id = agent(1);
    let now = Instant::now();
    live.show(&[(id.clone(), "ses_1".into())], now);
    let (reqs, _, said) = live.plug_with_reqs(&id, "http://127.0.0.1:9");
    said.send(Incoming::Failed(WireError::new(
        "GET",
        "/api/session/ses_1/message?limit=80&order=desc",
        WireKind::TimedOut,
    )))
    .unwrap();
    live.drain(now);
    assert!(
        live.loading_error("ses_1").is_some(),
        "failed read surfaces loading error"
    );
    let wait = live.next(now).expect("retry scheduled");
    assert_eq!(wait, Duration::from_secs(1));
    assert!(!live.due_reads(now + Duration::from_millis(500)));
    assert!(live.due_reads(now + Duration::from_secs(1)));
    let queued: Vec<Request> = reqs.try_iter().collect();
    assert!(
        queued
            .iter()
            .any(|r| matches!(r, Request::Session(s) if s == "ses_1")),
        "scheduled retry re-requests messages"
    );
    said.send(Incoming::Messages {
        session: "ses_1".to_owned(),
        messages: Vec::new(),
    })
    .unwrap();
    live.drain(now + Duration::from_secs(1));
    assert_eq!(live.loading_error("ses_1"), None);
}

#[test]
fn auth_rejection_is_caught_across_stream_send_and_pending_variants() {
    let unauth = |method: &'static str, path: &str| {
        WireError::new(
            method,
            path,
            WireKind::Status {
                status: 401,
                tag: None,
                message: None,
            },
        )
    };
    let cases = [
        Incoming::StreamDown(unauth("GET", "/api/event")),
        Incoming::SendFailed {
            session: "ses_1".to_owned(),
            id: "msg_1".to_owned(),
            error: unauth("POST", "/api/session/ses_1/prompt"),
        },
        Incoming::Pending {
            session: "ses_1".to_owned(),
            directory: None,
            epoch: 0,
            permissions: Err(unauth("GET", "/api/session/ses_1/permission")),
            forms: Ok(Vec::new()),
        },
    ];
    for incoming in cases {
        let mut live = Live::default();
        let id = agent(1);
        let now = Instant::now();
        live.show(&[(id.clone(), "ses_1".into())], now);
        let (_, said) = live.plug(&id, "http://127.0.0.1:9");
        said.send(incoming).unwrap();
        live.drain(now);
        assert_eq!(live.seen(&id), Some(Seen::Stopped(&Why::Rejected)));
        assert!(!live.holds_credential());
    }
}

#[test]
fn repeated_auth_rejections_escalate_backoff_without_premature_reset() {
    let mut live = Live::default();
    let id = agent(1);
    let now = Instant::now();
    live.show(&[(id.clone(), "ses_1".into())], now);
    live.due(now);
    let (_, said1) = live.plug(&id, "http://127.0.0.1:9");
    said1
        .send(Incoming::StreamDown(WireError::new(
            "GET",
            "/api/event",
            WireKind::Status {
                status: 401,
                tag: None,
                message: None,
            },
        )))
        .unwrap();
    live.drain(now);
    assert_eq!(live.next(now), Some(FIRST));

    let t2 = now + FIRST;
    assert_eq!(live.due(t2).len(), 1);
    live.connect(
        &id,
        Target {
            url: "http://127.0.0.1:9".to_owned(),
            secret: Some(secret("still-bad")),
            remote: false,
        },
        None,
    );
    // Simulate a second rejection before OpenCode ever confirmed Opened/Messages.
    live.stop(&id, Why::Rejected, t2);
    assert_eq!(
        live.next(t2),
        Some(FIRST * 2),
        "backoff must escalate when OpenCode never confirmed the connection"
    );
}

#[test]
fn unrelated_run_ended_does_not_spam_pending_reads_and_stale_pending_epoch_is_dropped() {
    let mut live = Live::default();
    let id = agent(1);
    let now = Instant::now();
    live.show(&[(id.clone(), "ses_1".into())], now);
    let (reqs, _, said) = live.plug_with_reqs(&id, "http://127.0.0.1:9");

    // Execution ended on an unrelated session must NOT queue Request::Pending.
    said.send(Incoming::Event {
        ty: "session.execution.succeeded".to_owned(),
        data: serde_json::json!({"sessionID": "ses_other"}),
    })
    .unwrap();
    live.drain(now);
    assert!(reqs.try_recv().is_err(), "unrelated session ignored");

    // Request pending for followed session (gets epoch 1), then SSE permission
    // event bumps epoch to 2; delayed epoch 1 snapshot must be dropped.
    said.send(Incoming::Event {
        ty: "session.execution.succeeded".to_owned(),
        data: serde_json::json!({"sessionID": "ses_1"}),
    })
    .unwrap();
    live.drain(now);
    let Request::Pending { epoch: epoch1, .. } =
        reqs.try_recv().expect("followed session reads pending")
    else {
        panic!("expected Request::Pending");
    };
    assert!(epoch1 >= 1);

    said.send(Incoming::Event {
        ty: "permission.asked".to_owned(),
        data: serde_json::json!({"id": "per_new", "sessionID": "ses_1"}),
    })
    .unwrap();
    live.drain(now);

    said.send(Incoming::Pending {
        session: "ses_1".to_owned(),
        directory: None,
        epoch: epoch1,
        permissions: Ok(Vec::new()),
        forms: Ok(Vec::new()),
    })
    .unwrap();
    assert!(
        live.drain(now).is_empty(),
        "stale pending snapshot superseded by SSE event must be dropped"
    );
    // Dropping a stale snapshot schedules one replacement read so other
    // pre-existing requests in that snapshot are not lost.
    assert!(matches!(reqs.try_recv(), Ok(Request::Pending { .. })));
}

#[test]
fn native_id_change_on_same_resource_rebinds_and_expedite_transport_wakes_retries() {
    let mut live = Live::default();
    let id = agent(1);
    let now = Instant::now();
    live.show(&[(id.clone(), "ses_old".into())], now);
    let _ = live.plug(&id, "http://127.0.0.1:9");

    // Same resource id with a different native session must rebind.
    assert!(live.show(&[(id.clone(), "ses_new".into())], now));
    assert_eq!(live.seen(&id), Some(Seen::Looking));
    assert!(!live.holds_credential());

    // Transport recovery expedites NotConnected/Busy but not Denied.
    live.due(now);
    live.stop(&id, Why::Busy, now);
    assert_eq!(live.next(now), Some(FIRST));
    assert!(live.expedite_transport(now));
    assert_eq!(live.next(now), Some(Duration::ZERO));

    // Stopping a local forward synchronously drops the connection, revokes
    // its write lane and credential, and schedules an immediate re-ask.
    live.due(now);
    let _ = live.plug(&id, "http://127.0.0.1:4096");
    let (_, retired) = live.invalidate_forward(4096, now);
    assert!(retired.contains("ses_new"));
    assert!(
        !live.holds_credential(),
        "released local port must not retain authenticated workers"
    );
    assert!(live.writer(&id).is_none());
    assert_eq!(live.next(now), Some(Duration::ZERO));
    assert_eq!(live.due(now).len(), 1);
}

#[test]
fn permanent_message_read_failure_shows_error_without_automatic_retry() {
    let mut live = Live::default();
    let id = agent(1);
    let now = Instant::now();
    live.show(&[(id.clone(), "ses_1".into())], now);
    let (_, _, said) = live.plug_with_reqs(&id, "http://127.0.0.1:9");
    said.send(Incoming::Failed(WireError::new(
        "GET",
        "/api/session/ses_1/message?limit=80&order=desc",
        WireKind::Status {
            status: 400,
            tag: None,
            message: None,
        },
    )))
    .unwrap();
    live.drain(now);
    assert!(live.loading_error("ses_1").is_some());
    assert_eq!(
        live.next(now),
        None,
        "permanent 4xx must not loop on automatic retry"
    );
}

#[test]
fn exact_session_path_matching_distinguishes_prefix_overlapping_ids() {
    let mut live = Live::default();
    let p1 = agent(1);
    let p10 = agent(10);
    let now = Instant::now();
    live.show(
        &[(p1.clone(), "ses_1".into()), (p10.clone(), "ses_10".into())],
        now,
    );
    let (_, _, said) = live.plug_with_reqs(&p1, "http://127.0.0.1:9");
    live.connect(
        &p10,
        Target {
            url: "http://127.0.0.1:9".to_owned(),
            secret: None,
            remote: false,
        },
        None,
    );
    said.send(Incoming::Failed(WireError::new(
        "GET",
        "/api/session/ses_10/message?limit=80&order=desc",
        WireKind::TimedOut,
    )))
    .unwrap();
    live.drain(now);
    assert_eq!(live.loading_error("ses_1"), None);
    assert!(live.loading_error("ses_10").is_some());
}

#[test]
fn removing_one_pane_drops_its_queued_credential_while_another_pane_waits() {
    let mut live = Live::default();
    let p1 = agent(1);
    let p2 = agent(2);
    let now = Instant::now();
    live.show(
        &[(p1.clone(), "ses_1".into()), (p2.clone(), "ses_2".into())],
        now,
    );
    let asks = live.due(now);
    let first_ask = asks.iter().find(|(id, _)| id == &p1).unwrap().1;
    let answer1 = live.answerer(p1, first_ask);
    answer1(Ok(EndpointAnswer::Endpoint(ProviderEndpoint {
        provider: "opencode".to_owned(),
        url: "http://127.0.0.1:9".to_owned(),
        port: 9,
        auth: EndpointAuth::Basic {
            username: "opencode".to_owned(),
            password: secret("pane1-secret"),
        },
    })));
    // Hide pane 1 while pane 2 is still awaiting its ask.
    live.show(&[(p2, "ses_2".into())], now);
    assert_eq!(
        live.drain_queued_answers(),
        0,
        "pane 1's queued credential must drop immediately even while pane 2 still waits"
    );
}

#[test]
fn pruning_unfollowed_session_clears_read_state_and_keeps_followed_state() {
    let mut live = Live::default();
    let now = Instant::now();
    let url = "http://127.0.0.1:9";
    let p1 = agent(1);
    let p2 = agent(2);
    live.show(
        &[
            (p1.clone(), "ses_1".to_owned()),
            (p2.clone(), "ses_2".to_owned()),
        ],
        now,
    );
    let (_, said) = live.plug(&p1, url);
    live.connect(
        &p2,
        Target {
            url: url.to_owned(),
            secret: None,
            remote: false,
        },
        None,
    );
    for session in ["ses_1", "ses_2"] {
        said.send(Incoming::Failed(WireError::new(
            "GET",
            &format!("/api/session/{session}/message?limit=80&order=desc"),
            WireKind::TimedOut,
        )))
        .unwrap();
    }
    live.drain(now);
    assert!(live.loading_error("ses_1").is_some());
    assert!(live.loading_error("ses_2").is_some());

    let (changed, _, retired) =
        live.show_with_topology(&[(p1, "ses_1".to_owned())], |id, _| id != &p2, now);
    assert!(changed);
    assert!(retired.contains("ses_2"));
    assert!(live.loading_error("ses_1").is_some());
    assert!(live.loading_error("ses_2").is_none());
    assert_eq!(live.conns[url].sessions.len(), 1);
    assert!(live.conns[url].sessions.contains("ses_1"));
}

#[test]
fn warm_pane_promotes_instantly_on_return_and_caps_or_drops_on_topology_removal() {
    let mut live = Live::default();
    let now = Instant::now();
    let p1 = agent(1);
    live.show(&[(p1.clone(), "ses_1".into())], now);
    let _ = live.plug(&p1, "http://127.0.0.1:9");
    let gen_before = live.conn_generation(&p1);

    // Switch away: write access revokes immediately, connection stays warm.
    live.show(&[], now);
    assert!(live.writer(&p1).is_none());
    assert!(live.holds_credential());
    assert_eq!(live.next(now), Some(WARM_GRACE));

    // Return before WARM_GRACE: promotes back to Open with exact same conn
    // generation and zero new endpoint asks.
    live.show(
        &[(p1.clone(), "ses_1".into())],
        now + Duration::from_secs(5),
    );
    assert_eq!(live.conn_generation(&p1), gen_before);
    assert!(live.writer(&p1).is_some());
    assert!(live.due(now + Duration::from_secs(5)).is_empty());

    // Removing the agent session from topology drops warm connection at once.
    live.show(&[], now + Duration::from_secs(6));
    live.show_with_topology(&[], |_, _| false, now + Duration::from_secs(6));
    assert!(!live.holds_credential());

    // Cap at MAX_WARM_PANES: 5th warm pane evicts the oldest warm pane AND
    // harvests already-queued acceptance receipts from the evicted connection.
    let mut first_said = None;
    for n in 1..=5u32 {
        let id = agent(n);
        let at = now + Duration::from_secs(u64::from(n));
        live.show(&[(id.clone(), format!("ses_{n}"))], at);
        let (_, _, said) = live.plug_with_reqs(&id, &format!("http://127.0.0.1:{}", 4100 + n));
        if n == 1 {
            first_said = Some(said);
        }
    }
    first_said
        .unwrap()
        .send(Incoming::PromptAccepted {
            session: "ses_1".to_owned(),
            id: "msg_evicted".to_owned(),
        })
        .unwrap();
    let (_, receipts, retired) =
        live.show_with_topology(&[], |_, _| true, now + Duration::from_secs(10));
    assert_eq!(live.conns.len(), MAX_WARM_PANES);
    assert!(
        live.seen(&agent(1)).is_none(),
        "oldest warm pane evicted by cap"
    );
    assert!(retired.contains("ses_1"));
    assert!(matches!(
        receipts.as_slice(),
        [(Incoming::PromptAccepted { id, .. }, _, _)] if id == "msg_evicted"
    ));
}

#[test]
fn warm_pane_does_not_inherit_replacement_credential_at_same_url() {
    let mut live = Live::default();
    let now = Instant::now();
    let p1 = agent(1);
    let p2 = agent(2);
    let url = "http://127.0.0.1:4096";
    live.show(
        &[(p1.clone(), "ses_1".into()), (p2.clone(), "ses_2".into())],
        now,
    );
    live.due(now);
    let target = |pw: &str| Target {
        url: url.to_owned(),
        secret: Some(secret(pw)),
        remote: false,
    };
    live.connect(&p1, target("pw-old"), None);
    live.connect(&p2, target("pw-old"), None);

    // Hide p1 (parked warm at old generation), then p2 rotates password at same URL.
    live.show(
        &[(p2.clone(), "ses_2".into())],
        now + Duration::from_secs(1),
    );
    live.connect(&p2, target("pw-new"), None);

    // Returning to p1 must NOT promote onto p2's newer generation; it must re-ask.
    live.show(
        &[(p1.clone(), "ses_1".into()), (p2, "ses_2".into())],
        now + Duration::from_secs(2),
    );
    assert!(
        live.writer(&p1).is_none(),
        "warm pane must never inherit a replacement connection generation"
    );
    assert_eq!(live.seen(&p1), Some(Seen::Looking));
}

#[test]
fn hidden_warm_stream_down_does_not_spin_wakes_and_reschedules_on_promotion() {
    let mut live = Live::default();
    let now = Instant::now();
    let p1 = agent(1);
    live.show(&[(p1.clone(), "ses_1".into())], now);
    let (_, said) = live.plug(&p1, "http://127.0.0.1:9");

    // Hide p1, then its stream drops while warm.
    live.show(&[], now);
    said.send(Incoming::StreamDown(WireError::new(
        "GET",
        "/api/event",
        WireKind::TimedOut,
    )))
    .unwrap();
    live.drain(now + Duration::from_secs(1));

    // Past the 4s recheck time, hidden warm-only conn must wake ONLY for warm
    // expiry (not 0ms spin) and due() must not consume its recheck.
    let later = now + Duration::from_secs(10);
    assert_eq!(
        live.next(later),
        Some(WARM_GRACE.saturating_sub(Duration::from_secs(10)))
    );
    assert!(live.due(later).is_empty());

    // Returning promotes p1 and immediately exposes its overdue recheck.
    live.show(&[(p1, "ses_1".into())], later);
    assert_eq!(live.next(later), Some(Duration::ZERO));
    assert_eq!(live.due(later).len(), 1);
}
