//! `next-attention` opens a pane's question; `answer-ask` answers it.

use std::collections::{BTreeMap, HashMap};

use super::args::bare_action;
use super::test_support::{fx, tid, two_pane_workspace};
use crate::attach::pane_state::PaneSlot;

/// `C-a q` on a pane that said its question opens it; a row answers it
/// there, a stale id bells, and once the pane's shell is back nothing is
/// typed (the question is only withdrawn).
#[test]
fn next_attention_opens_the_question_and_answer_ask_answers_it() -> Result<(), String> {
    let mut f = fx(two_pane_workspace());
    let mut slot = PaneSlot::new_with_size(20, 4).map_err(|err| err.to_string())?;
    slot.attention = true;
    slot.ask = Some(phux_client_core::ask::AskMarker {
        id: "q1".to_owned(),
        question: "Deploy?".to_owned(),
        suggestions: vec!["Yes".to_owned(), "No".to_owned()],
    });
    let mut panes = HashMap::from([(tid(2), slot)]);
    let effects = f.run_in(&bare_action("next-attention"), &panes);
    assert_eq!(effects.set_focus, Some(tid(2)));
    assert_eq!(f.overlays.depth(), 1, "the question is open");

    let answer = |id: &str, text: Option<&str>| {
        let mut args = BTreeMap::from([("id".to_owned(), toml::Value::from(id))]);
        if let Some(text) = text {
            args.insert("text".to_owned(), toml::Value::from(text));
        }
        crate::attach::resolved("answer-ask", args)
    };
    let reply = f.run_in(&answer("q1", Some("No")), &panes).answer_ask;
    let reply = reply.ok_or("answered")?;
    assert_eq!(
        (reply.pane, reply.id, reply.text),
        (tid(2), "q1".to_owned(), Some("No".to_owned()))
    );
    assert!(f.run_in(&answer("q0", Some("No")), &panes).bell, "stale id");
    let mut elsewhere = answer("q1", Some("No"));
    (elsewhere.args).insert("resource".to_owned(), toml::Value::from("@1"));
    assert!(f.run_in(&elsewhere, &panes).bell, "that pane asks nothing");

    // One that a row may cut is read whole before it is sent.
    let depth = f.overlays.depth();
    let mut long = answer("q1", Some(&"yes ".repeat(20)));
    assert!(f.run_in(&long, &panes).answer_ask.is_none());
    assert_eq!(f.overlays.depth(), depth + 1);
    long.args
        .insert("read".to_owned(), toml::Value::Boolean(true));
    assert!(f.run_in(&long, &panes).answer_ask.is_some());

    panes.get_mut(&tid(2)).ok_or("pane 2")?.asker_gone = true;
    let reply = f.run_in(&answer("q1", Some("No")), &panes).answer_ask;
    assert_eq!(
        reply.ok_or("withdrawn")?.text,
        None,
        "nothing typed into the shell"
    );
    assert!(
        f.rename_notice
            .is_some_and(|said| said.contains("finished"))
    );
    Ok(())
}
