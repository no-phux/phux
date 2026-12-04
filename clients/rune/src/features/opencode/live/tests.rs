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
    assert!(!live.holds_credential(), "the pane closed");

    live.show(&[(agent(1), "ses_1".into())], now);
    live.due(now);
    live.connect(&agent(1), target(), Some(&waker));
    assert!(live.holds_credential());
    // The answers came through a client the window no longer has.
    live.client = Some(Weak::new());
    assert!(live.keep(None));
    assert!(!live.holds_credential(), "the client changed");
    assert!(live.seen(&agent(1)).is_none());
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
