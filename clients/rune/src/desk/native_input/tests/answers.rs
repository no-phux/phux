//! Answering an agent's question from its card over the terminal: a chip
//! takes no text, so the phone's keyboard stays with the terminal while the
//! answer is in flight and once the card goes (phux-cf5ww.13).
use super::*;
use phux_client_runtime::control::Event;
use rune::TouchPhase;

#[test]
fn answering_a_question_chip_keeps_the_terminal_keyboard() {
    let (client, mut rt) = crate::test_support::input_fixture();
    native(&mut rt.state);
    rt.state.connection.topology = client.with_control(|control| control.topology().cloned());
    rt.state.phone.as_mut().unwrap().keyboard = true;
    rt.set_viewport((393.0, 852.0), 2.0);
    rt.set_system_reduced_motion(true);
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    rt.state.activities.apply(
        &Event::AgentAsked {
            terminal_id: terminal.clone(),
            question_id: "deploy".into(),
            text: "Deploy to prod?".into(),
            suggestions: vec!["y".into(), "n".into()],
            waiting_seconds: None,
            resource: None,
        },
        &[],
    );
    crate::test_support::drive::settle_layout(&mut rt);
    let mut bridge = Bridge::default();
    bridge.reconcile(&mut rt);
    assert_eq!(bridge.snapshot(&rt).kind, "terminal");

    let chip = format!("chip-{terminal}-y");
    crate::test_support::drive::press(&mut rt, &chip, TouchPhase::Ended);
    bridge.reconcile(&mut rt);
    assert_eq!(
        bridge.snapshot(&rt).kind,
        "terminal",
        "the answer in flight keeps the keyboard on the terminal"
    );

    // The agent has its answer: the card goes.
    rt.state.activities.apply(
        &Event::AgentAskedState {
            terminal_id: terminal,
            asked: false,
        },
        &[],
    );
    crate::test_support::drive::settle_layout(&mut rt);
    assert!(rt.find(&chip).is_none(), "the card is gone");
    bridge.reconcile(&mut rt);
    let snapshot = bridge.snapshot(&rt);
    assert_eq!(snapshot.kind, "terminal", "the keyboard comes back to it");
    assert!(snapshot.wanted, "and is up");
}
