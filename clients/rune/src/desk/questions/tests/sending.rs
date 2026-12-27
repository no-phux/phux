//! An answer on its way says so in the row that sent it, and under the
//! question only once the agent is slow.

use super::*;
use crate::activity::Ask;
use crate::test_support::play;
use crate::ui::delay::SLOW_AFTER;
use crate::ui::seen;

#[test]
fn the_row_that_sent_an_answer_says_so_in_its_place() {
    let (desk, terminal) = asking_desk(true);
    let shown = terminal;
    let mut rt = crate::test_support::runtime(
        desk,
        |desk, cx| {
            let t = crate::ui::Tokens::for_window(desk, cx);
            let ask = Ask {
                id: ask_id(),
                text: "Title".into(),
                suggestions: vec![],
                since: None,
                surface: None,
            };
            let terminal = ResourceId::local(1);
            rune::el()
                .w_full()
                .child(crate::ui::questions::panel(desk, &terminal, &ask, &t))
        },
        (480.0, 400.0),
        rune::Env::new(true, crate::test_support::SCALE),
    );
    play(&mut rt, 0.5);
    let owner = rt
        .state
        .inbox
        .questions
        .owner(&shown, &ask_id())
        .unwrap()
        .clone();
    let yes = owner.widget(Widget::Action("yes"));
    let no = owner.widget(Widget::Action("no"));

    // Seed the answer on its way, as `answer_from` leaves it once scheduled:
    // this window has no server to schedule on.
    let from = yes.clone();
    rt.update(move |d, _| {
        let questions = &mut d.inbox.questions;
        questions.pending.insert(7, owner.clone());
        questions.status.insert(owner.clone(), SUBMITTING.into());
        questions.sent_from.insert(owner, from);
    });
    play(&mut rt, 0.05);
    assert_eq!(
        crate::ui::element(&rt, &yes).label.as_deref(),
        Some("Sending…")
    );
    assert_ne!(
        crate::ui::element(&rt, &no).label.as_deref(),
        Some("Sending…")
    );
    assert_eq!(seen(&rt, "question-sending-slow"), Some(0.0));
    play(&mut rt, SLOW_AFTER + 0.3);
    assert!(
        seen(&rt, "question-sending-slow").is_some_and(|o| o > 0.9),
        "a slow agent earns a line"
    );
    assert!(!crate::ui::shows(&rt, "ACP"), "no protocol names");
}

fn ask_id() -> String {
    "acp-question:1".into()
}
