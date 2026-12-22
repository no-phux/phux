//! Answering an ask about a screen this window drives (`phux ask --surface`)
//! hands the screen back to the agent.
use phux_client_runtime::control::Event;
use phux_protocol::ids::ResourceId;

/// Answering an ask about a screen this window drives hands the screen back
/// to the agent first.
#[test]
fn answering_an_ask_hands_its_screen_back() -> Result<(), String> {
    let (client, mut rt) = crate::test_support::input_fixture();
    rt.frame(0.0);
    let terminal_id = (rt.state.connection.shown.as_ref())
        .ok_or("a shown pane")?
        .resource
        .clone();
    rt.state.connection.topology = client.topology();
    let screen = ResourceId::local(42);
    rt.state.activities.apply(
        &Event::AgentAsked {
            terminal_id: terminal_id.clone(),
            question_id: "sign-in".into(),
            text: "Sign in to GitHub on this screen, then tap Done".into(),
            suggestions: vec!["Done".into()],
            waiting_seconds: None,
            resource: Some(screen.clone()),
        },
        &[],
    );
    let now = std::time::Instant::now();
    let input = &mut rt.state.connection.resources.input;
    if input.take_lease(&screen, now).is_none() {
        return Err("the first touch takes the screen".into());
    }
    if !rt.state.document_driving(&screen) {
        return Err("this window drives the screen".into());
    }
    rt.update(|d, _| d.answer(&terminal_id, "sign-in", "Done"));
    if rt.state.document_driving(&screen) {
        return Err("answering hands the screen back".into());
    }
    Ok(())
}
