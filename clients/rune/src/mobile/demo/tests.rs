use std::sync::Arc;

use phux_client_runtime::control::Status;
use phux_protocol::ids::ResourceId;

use super::super::{HostKind, Platform};
use crate::test_support::drive::{poll_at, press};

/// The demo on a phone window with memory preferences, set up and polled
/// as the app runs it.
fn demo() -> rune::Runtime<crate::Desk> {
    let launch = crate::launch::Resolved::embedded(None);
    let mut desk = crate::Desk::with_preferences(&launch, None, rune::prefs::Prefs::memory());
    desk.native = Some(Platform::new(
        phux_client_runtime::Target::uds("/nonexistent"),
        HostKind::Rune,
    ));
    let desk = super::open(desk.with_phone(true));
    let mut rt = crate::test_support::app(desk, (393.0, 852.0), 2.0);
    rt.set_system_reduced_motion(true);
    rt.update(|d, _| d.listen(Arc::new(|| {})));
    for n in 0..30 {
        poll_at(&mut rt, f64::from(n) * 0.1);
    }
    rt
}

#[test]
fn the_demo_opens_on_three_agent_panes_without_dialing() {
    let mut rt = demo();
    let client = rt
        .state
        .connection
        .client
        .clone()
        .expect("the demo's client");
    let panes: Vec<_> = (rt.state.connection.topology.as_ref().unwrap().panes.iter())
        .map(|pane| pane.terminal_id.clone())
        .collect();
    assert_eq!(panes, (1..=3).map(ResourceId::local).collect::<Vec<_>>());
    let first = ResourceId::local(1);
    assert_eq!(
        rt.state.shown_resource(),
        Some(&first),
        "it opens on the question"
    );
    assert!(
        rt.state.activities.ask(&first).is_some(),
        "the first agent asks"
    );
    assert!(rt.state.demo());
    assert!(rt.find("phone-demo-exit").is_some(), "it says it is a demo");
    // The question's answer only marks it answered.
    press(
        &mut rt,
        &format!("chip-{first}-Not yet"),
        rune::TouchPhase::Ended,
    );
    poll_at(&mut rt, 4.0);
    assert!(rt.state.activities.ask(&first).is_none(), "answered");
    assert!(!rt.state.answering(&first), "nothing waits on a delivery");
    let said = rt.state.notice.as_ref().map(|notice| notice.text.as_str());
    assert!(
        !said.is_some_and(|text| text.starts_with("Answer not sent")),
        "{said:?}"
    );
    assert!(
        rt.find(&format!("ask-{first}")).is_none(),
        "the card is gone"
    );
    // No connection was made: the seeded client is the one it still has,
    // attached, never redialed, and nothing it sent was kept for a server.
    let now = rt.state.connection.client.as_ref().unwrap();
    assert!(
        Arc::ptr_eq(&client, now),
        "never replaced by a dialed client"
    );
    assert_eq!(rt.state.connection.status, Status::Attached);
    assert!(rt.state.connection.error.is_none());
    assert!(
        client.take_outbound().is_empty(),
        "nothing waits to be sent"
    );
}

#[test]
fn new_session_in_the_demo_says_to_pair_instead_of_waiting() {
    let mut rt = demo();
    rt.update(|d, _| d.new_session());
    assert!(rt.state.link.creating.is_some(), "the create was sent");
    for n in 0..3 {
        poll_at(&mut rt, 4.0 + f64::from(n) * 0.1);
    }
    assert!(rt.state.link.creating.is_none(), "answered, not pending");
    let notice = rt.state.notice.as_ref().expect("a notice");
    assert_eq!(notice.text, super::PAIR);
    assert_eq!(notice.action.as_ref().map(|offer| offer.0), Some("Pair"));
}

#[test]
fn typing_in_the_demo_says_to_pair_once() {
    let mut rt = demo();
    for (n, letter) in (0..).zip(["l", "s"]) {
        let key = crate::keys::plain(rune::Key::Text(letter.into()));
        rt.update(|d, tx| {
            d.key(&key, tx);
        });
        poll_at(&mut rt, 4.0 + f64::from(n) * 0.1);
    }
    let notices = (rt.state.toasts().entries().iter())
        .filter(|toast| toast.options.text == super::PAIR)
        .count();
    assert_eq!(notices, 1, "said once, not per key");
}
