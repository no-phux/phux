//! An ask with no id can't take an answer from Rune (the runtime refuses to
//! type into it): its card says so in plain words and offers nothing that
//! would only fail, and Return takes you to its pane (phux-kw8z8.12).
use phux_client_runtime::control::Event;
use rune::Key;

use crate::test_support::assert_no_typing;

#[test]
fn an_ask_with_no_id_sends_you_to_its_pane_instead_of_a_dead_reply() -> Result<(), String> {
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
            question_id: String::new(),
            text: "Deploy to staging?".into(),
            suggestions: vec!["Yes".into(), "No".into()],
            waiting_seconds: None,
            resource: None,
        },
        &[],
    );
    rt.update(|d, _| d.toggle_inbox());
    rt.frame(0.0);
    let tree = rt.accessibility_json().to_string();
    if !tree.contains(super::super::IN_ITS_PANE) {
        return Err(format!("the card says where to answer: {tree}"));
    }
    let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).collect();
    if keys
        .iter()
        .any(|k| k.starts_with("chip-") || k == "inbox-reply")
    {
        return Err(format!("no answer control that can only fail: {keys:?}"));
    }
    rt.update(|d, _| d.inbox.reply.insert("Yes"));
    rt.key(crate::keys::plain(Key::Enter));
    rt.frame(0.0);
    if rt.state.inbox.open || !rt.state.inbox.answers.is_empty() || rt.state.notice.is_some() {
        return Err("Return opens the pane: no answer, no refusal toast".into());
    }
    assert_no_typing(&client);
    Ok(())
}
