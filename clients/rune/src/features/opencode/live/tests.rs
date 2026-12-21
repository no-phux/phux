use super::*;

fn agent(n: u32) -> ResourceId {
    ResourceId::local(n)
}

fn secret(s: &str) -> EndpointSecret {
    EndpointSecret::new(s.to_owned())
}

#[test]
fn backoff_doubles_to_a_minute() {
    let secs: Vec<u64> = (1..=8).map(|n| backoff(n).as_secs()).collect();
    assert_eq!(secs, [2, 4, 8, 16, 32, 60, 60, 60]);
}

#[test]
fn a_shown_pane_is_asked_for_once_then_waits_for_its_answer() {
    let mut live = Live::default();
    let now = Instant::now();
    assert!(live.show(&[(agent(1), "ses_1".into())], now));
    assert_eq!(live.seen(&agent(1)), Some(Seen::Looking));
    let asks = live.due(now);
    assert_eq!(asks.len(), 1);
    assert!(live.due(now + MOST).is_empty(), "asked: no second ask");
    assert_eq!(live.next(now), None, "nothing to wake for");
}

#[test]
fn a_refusal_that_may_change_is_asked_again_with_backoff_and_others_are_not() {
    let mut live = Live::default();
    let now = Instant::now();
    live.show(
        &[(agent(1), "ses_1".into()), (agent(2), "ses_2".into())],
        now,
    );
    live.due(now);
    let stale = Why::Refused(phux_protocol::agent_endpoint::EndpointRefusalCode::Stale);
    live.stop(&agent(1), stale.clone(), now);
    live.stop(&agent(2), Why::Denied, now);
    assert_eq!(live.seen(&agent(1)), Some(Seen::Stopped(&stale)));
    assert_eq!(live.seen(&agent(2)), Some(Seen::Stopped(&Why::Denied)));
    assert_eq!(live.next(now), Some(FIRST));
    assert!(
        live.due(now + FIRST / 2).is_empty(),
        "not before the backoff"
    );
    let asks = live.due(now + FIRST);
    assert_eq!(
        asks.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(),
        [agent(1)]
    );
    assert_eq!(
        live.seen(&agent(1)),
        Some(Seen::Stopped(&stale)),
        "says why while it asks again"
    );
    live.stop(&agent(1), stale, now);
    assert_eq!(live.next(now), Some(FIRST * 2), "longer the second time");
}

#[test]
fn a_satellite_pane_is_never_asked_for() {
    let mut live = Live::default();
    let now = Instant::now();
    let id = ResourceId::satellite("lab", 3);
    live.show(&[(id.clone(), "ses_1".into())], now);
    assert!(live.due(now).is_empty());
    assert!(matches!(live.seen(&id), Some(Seen::Stopped(Why::Satellite(host))) if host == "lab"));
}

#[test]
fn an_answer_for_a_pane_since_hidden_or_asked_again_is_dropped() {
    let mut live = Live::default();
    let now = Instant::now();
    live.show(&[(agent(1), "ses_1".into())], now);
    let (id, ask) = live.due(now).remove(0);
    let refused = || Err(EndpointError::Unsupported);
    live.answerer(id.clone(), ask - 1)(refused());
    assert!(live.answers().is_empty(), "an earlier ask");
    live.answerer(id.clone(), ask)(refused());
    assert_eq!(live.answers().len(), 1);
    live.show(&[], now);
    live.answerer(id, ask)(refused());
    assert!(live.answers().is_empty(), "the pane is gone");
}

#[test]
fn only_opencodes_basic_auth_or_none_is_used() {
    let basic = |username: &str| EndpointAuth::Basic {
        username: username.to_owned(),
        password: EndpointSecret::new("pw".to_owned()),
    };
    assert_eq!(credential(basic("opencode")), Ok(Some(secret("pw"))));
    assert_eq!(credential(EndpointAuth::None), Ok(None));
    assert_eq!(credential(basic("admin")), Err(Why::Auth));
    assert_eq!(credential(EndpointAuth::Unknown), Err(Why::Auth));
}

#[test]
fn the_credential_is_never_printed_and_drops_with_the_pane_or_the_client() {
    let mut live = Live::default();
    let now = Instant::now();
    let waker: Waker = Arc::new(|| {});
    live.show(&[(agent(1), "ses_1".into())], now);
    live.due(now);
    let target = || Target {
        // Nothing listens on the discard port: the workers just fail.
        url: "http://127.0.0.1:9".to_owned(),
        secret: Some(secret("hunter2-secret")),
        remote: false,
    };
    assert!(!format!("{:?}", target()).contains("hunter2"));
    live.connect(&agent(1), target(), Some(&waker));
    assert!(live.holds_credential());
    let printed = format!("{live:?} {live:#?}");
    assert!(!printed.contains("hunter2"), "{printed}");
    assert!(printed.contains("<redacted>"), "{printed}");

    live.show(&[], now);
    assert!(
        live.writer(&agent(1)).is_none(),
        "hiding revokes write access immediately"
    );
    assert!(
        live.holds_credential(),
        "same-source connection stays warm inside WARM_GRACE"
    );
    live.evict_expired(now + WARM_GRACE);
    assert!(
        !live.holds_credential(),
        "expired warm pane drops credential"
    );

    live.show(&[(agent(1), "ses_1".into())], now);
    live.due(now);
    live.connect(&agent(1), target(), Some(&waker));
    assert!(live.holds_credential());
    // The answers came through a client the window no longer has.
    live.client = Some(Weak::new());
    assert!(live.keep(None, None));
    assert!(!live.holds_credential(), "the client changed");
    assert!(live.seen(&agent(1)).is_none());
}

#[test]
fn keep_drops_queued_stale_answers_and_retires_on_server_incarnation_change() {
    use phux_protocol::agent_endpoint::ProviderEndpoint;

    let client = Arc::new(phux_client_runtime::Runtime::embedded(
        phux_client_runtime::control::ControlOptions::default(),
    ));
    let mut live = Live::default();
    let now = Instant::now();
    // Initial client attach without HELLO yet, then HELLO establishes server 1.
    assert!(live.keep(Some(&client), None));
    live.show(&[(agent(1), "ses_1".into())], now);
    let (id, ask) = live.due(now).remove(0);
    assert!(
        !live.keep(Some(&client), Some(&[1; 16])),
        "initial HELLO identity adopts without retiring"
    );
    assert!(
        !live.keep(Some(&client), None),
        "transient missing server id keeps held incarnation"
    );
    assert!(
        !live.keep(Some(&client), Some(&[1; 16])),
        "same server incarnation keeps held state"
    );

    let endpoint = || {
        Ok(EndpointAnswer::Endpoint(ProviderEndpoint {
            provider: "opencode".to_owned(),
            url: "http://127.0.0.1:9".to_owned(),
            port: 9,
            auth: EndpointAuth::Basic {
                username: "opencode".to_owned(),
                password: secret("queued-secret"),
            },
        }))
    };
    let already_queued = live.answerer(id.clone(), ask);
    let arrives_late = live.answerer(id, ask);
    already_queued(endpoint());
    assert_eq!(live.answers().len(), 1);
    // Re-queue one answer that sits unread when the incarnation changes.
    let queued_before_reset = live.answerer(agent(1), ask);
    queued_before_reset(endpoint());

    // Server incarnation change on the same Arc<Client> resets Live and drops
    // the old answer channel immediately.
    assert!(live.keep(Some(&client), Some(&[2; 16])));
    assert_eq!(
        live.drain_queued_answers(),
        0,
        "queued stale credential dropped immediately on reset"
    );
    // An in-flight worker from before the reset cannot queue into the new channel.
    arrives_late(endpoint());
    assert_eq!(live.drain_queued_answers(), 0);
    assert!(live.answers().is_empty());
}

#[test]
fn two_panes_on_one_server_share_a_connection_until_its_password_changes() {
    let mut live = Live::default();
    let now = Instant::now();
    let waker: Waker = Arc::new(|| {});
    live.show(
        &[(agent(1), "ses_1".into()), (agent(2), "ses_2".into())],
        now,
    );
    live.due(now);
    let target = |pw: &str| Target {
        url: "http://127.0.0.1:9".to_owned(),
        secret: Some(secret(pw)),
        remote: false,
    };
    live.connect(&agent(1), target("a"), Some(&waker));
    live.connect(&agent(2), target("a"), Some(&waker));
    assert_eq!(live.conns.len(), 1);
    let conn = live.conns.values().next().expect("one");
    assert_eq!(conn.sessions.len(), 2);
    live.connect(&agent(2), target("b"), Some(&waker));
    let conn = live.conns.values().next().expect("one");
    assert_eq!(conn.secret, Some(secret("b")));
    assert_eq!(conn.sessions.len(), 2, "kept following both");
    live.show(&[(agent(1), "ses_1".into())], now);
    assert_eq!(live.conns.len(), 1, "still used");
    live.show(&[], now);
    assert_eq!(live.conns.len(), 1, "kept warm for grace window");
    live.evict_expired(now + WARM_GRACE);
    assert!(live.conns.is_empty());
}

#[test]
fn a_stream_down_a_while_asks_the_server_again() {
    let mut live = Live::default();
    let now = Instant::now();
    let waker: Waker = Arc::new(|| {});
    live.show(&[(agent(1), "ses_1".into())], now);
    live.due(now);
    live.connect(
        &agent(1),
        Target {
            url: "http://127.0.0.1:9".to_owned(),
            secret: None,
            remote: false,
        },
        Some(&waker),
    );
    let conn = live.conns.values_mut().next().expect("one");
    conn.stream = Stream::Down;
    conn.recheck = Some(now + FIRST);
    assert_eq!(live.next(now), Some(FIRST));
    assert!(live.due(now).is_empty());
    assert_eq!(live.due(now + FIRST).len(), 1);
    assert_eq!(live.seen(&agent(1)), Some(Seen::Looking));
}

#[test]
fn a_stream_burst_shares_one_snapshot_that_survives_a_membership_change() {
    let mut live = Live::default();
    let now = Instant::now();
    let url = "http://127.0.0.1:9";
    let shown = [(agent(1), "one".to_owned()), (agent(2), "two".to_owned())];
    live.show(&shown, now);
    let (_, said) = live.plug(&agent(1), url);
    for _ in 0..128 {
        said.send(Incoming::Opened).expect("live stream");
    }
    let burst = live.drain(now);
    assert_eq!(burst.len(), 128);
    let snapshot = &burst[0].1;
    assert!(burst.iter().all(|(_, on, _)| Arc::ptr_eq(on, snapshot)));
    live.connect(
        &agent(2),
        Target {
            url: url.to_owned(),
            secret: None,
            remote: false,
        },
        None,
    );
    assert_eq!(live.conns[url].sessions.len(), 2);
    assert_eq!(snapshot.len(), 1);
    assert!(snapshot.contains("one"));
}

#[test]
fn an_endpoint_recheck_asks_every_open_pane_once_and_ignores_warm_only_urls() {
    let mut live = Live::default();
    let now = Instant::now();
    let url = "http://127.0.0.1:9";
    let warm_url = "http://127.0.0.1:10";
    let p1 = agent(1);
    let p2 = agent(2);
    let p3 = agent(3);
    let shown = [
        (p1.clone(), "ses_1".to_owned()),
        (p2.clone(), "ses_2".to_owned()),
        (p3.clone(), "ses_3".to_owned()),
    ];
    live.show(&shown, now);
    let (_writes1, _said1) = live.plug(&p1, url);
    live.connect(
        &p2,
        Target {
            url: url.to_owned(),
            secret: None,
            remote: false,
        },
        None,
    );
    let (_writes3, _said3) = live.plug(&p3, warm_url);
    live.show(&shown[..2], now);

    live.conns.get_mut(url).unwrap().recheck = Some(now);
    live.conns.get_mut(warm_url).unwrap().recheck = Some(now);
    let asks = live.due(now);
    assert_eq!(asks.len(), 2, "both open panes on the healthy URL ask");
    assert!(asks.iter().any(|(id, _)| id == &p1));
    assert!(asks.iter().any(|(id, _)| id == &p2));
    let conn = &live.conns[url];
    assert_eq!(conn.rechecks, 1);
    assert!(conn.recheck.is_none());
    let warm_conn = &live.conns[warm_url];
    assert_eq!(warm_conn.rechecks, 0);
    assert_eq!(warm_conn.recheck, Some(now));
    assert!(
        live.due(now).is_empty(),
        "a consumed recheck does not ask again"
    );
}

#[test]
fn confirming_a_session_read_resets_only_that_panes_backoff() {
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
    live.panes.get_mut(&p1).unwrap().tries = 2;
    live.panes.get_mut(&p2).unwrap().tries = 2;

    said.send(Incoming::Messages {
        session: "ses_1".to_owned(),
        messages: Vec::new(),
    })
    .unwrap();
    live.drain(now);
    assert_eq!(live.panes[&p1].tries, 0);
    assert_eq!(live.panes[&p2].tries, 2);

    said.send(Incoming::Opened).unwrap();
    live.drain(now);
    assert_eq!(live.panes[&p2].tries, 0);
}

#[test]
fn an_endpoint_recheck_keeps_the_receipt_lane_but_cannot_admit_writes() {
    use opencode_kit::wire_error::{WireError, WireKind};

    let mut live = Live::default();
    let now = Instant::now();
    let id = agent(1);
    let url = "http://127.0.0.1:9";
    let native = "ses_1";
    let shown = [(id.clone(), native.to_owned())];
    live.show(&shown, now);
    let (_, said) = live.plug(&id, url);
    let generation = live.conn_generation(&id);
    said.send(Incoming::StreamDown(WireError::new(
        "GET",
        "/api/event",
        WireKind::TimedOut,
    )))
    .unwrap();
    live.drain(now);
    let due = now + FIRST * 2;
    assert_eq!(live.due(due).len(), 1);
    live.show(&shown, due);
    assert!(live.writer(&id).is_none(), "no writes until reauthorized");
    said.send(Incoming::PromptAccepted {
        session: native.to_owned(),
        id: "msg_earlier".to_owned(),
    })
    .expect("the in-flight write still has somewhere to report");
    assert!(matches!(
        live.drain(due).as_slice(),
        [(Incoming::PromptAccepted { id, .. }, _, _)] if id == "msg_earlier"
    ));
    live.connect(
        &id,
        Target {
            url: url.to_owned(),
            secret: None,
            remote: false,
        },
        None,
    );
    assert_eq!(live.conn_generation(&id), generation);
    assert!(live.writer(&id).is_some());
}

#[test]
fn a_recheck_cannot_revive_an_endpoint_after_authentication_is_rejected() {
    use opencode_kit::wire_error::{WireError, WireKind};

    let mut live = Live::default();
    let id = agent(1);
    let now = Instant::now();
    live.show(&[(id.clone(), "ses_1".into())], now);
    let (_, said) = live.plug(&id, "http://127.0.0.1:9");
    let conn = live.conns.values_mut().next().unwrap();
    conn.recheck = Some(now);
    let (_, ask) = live.due(now).pop().unwrap();
    let answer = live.answerer(id.clone(), ask);
    said.send(Incoming::Failed(WireError::new(
        "GET",
        "/api/session/ses_1",
        WireKind::Status {
            status: 401,
            tag: None,
            message: None,
        },
    )))
    .unwrap();
    live.drain(now);
    answer(Err(EndpointError::Unsupported));
    assert!(
        live.answers().is_empty(),
        "a receipt from before the refusal is stale"
    );
    assert_eq!(live.seen(&id), Some(Seen::Stopped(&Why::Rejected)));
    assert!(!live.holds_credential());
}

#[test]
fn cached_transcript_reuse_is_restricted_to_authorized_resource() {
    let mut live = Live::default();
    let now = Instant::now();
    let authorized = agent(1);
    let other = agent(2);
    live.show(&[(authorized.clone(), "ses_1".to_owned())], now);
    let (_writes, _said) = live.plug(&authorized, "http://127.0.0.1:9");
    assert!(live.may_show_cached(&authorized, "ses_1"));
    assert!(!live.may_show_cached(&other, "ses_1"));
    assert!(live.may_show_cached(&other, "ses_unbound"));
}

mod recovery;
