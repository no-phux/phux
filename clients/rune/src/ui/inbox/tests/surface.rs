//! An ask that names a screen (`phux ask --surface`) offers to open it, and
//! opening it leaves the inbox for that screen.
use phux_client_runtime::control::Event;
use phux_protocol::ids::ResourceId;

use crate::test_support::drive::settle_layout;

#[test]
fn an_ask_with_a_screen_offers_to_open_it() -> Result<(), String> {
    let (client, mut rt) = crate::test_support::input_fixture();
    rt.frame(0.0);
    let terminal_id = (rt.state.connection.shown.as_ref())
        .ok_or("a shown pane")?
        .resource
        .clone();
    rt.state.connection.topology = client.topology();
    rt.state.activities.apply(
        &Event::AgentAsked {
            terminal_id,
            question_id: "sign-in".into(),
            text: "Sign in to GitHub on this screen, then tap Done".into(),
            suggestions: vec!["Done".into()],
            waiting_seconds: None,
            resource: Some(ResourceId::local(42)),
        },
        &[],
    );
    rt.update(|d, _| d.toggle_inbox());
    rt.frame(0.0);
    let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).collect();
    if !keys.iter().any(|k| k == "ask-surface-@42") {
        return Err(format!("the card offers its screen: {keys:?}"));
    }
    if !rt.accessibility_action("ask-surface-@42", rune::a11y::Action::Click, None) {
        return Err("the screen button takes a click".into());
    }
    settle_layout(&mut rt);
    if rt.state.inbox.open {
        return Err("opening the screen leaves the inbox".into());
    }
    Ok(())
}
