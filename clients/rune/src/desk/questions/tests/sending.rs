//! An answer on its way says so in the button that sent it, at that
//! button's width, and under the question only once the agent is slow.

use super::*;
use crate::activity::Ask;
use crate::ui::delay::{SHOW_AFTER, SLOW_AFTER};

fn opacity(rt: &rune::Runtime<Desk>, key: &str) -> Option<f32> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.opacity)
}

fn width(rt: &rune::Runtime<Desk>, key: &str) -> f32 {
    crate::ui::element(rt, key).rect[2]
}

fn run(rt: &mut rune::Runtime<Desk>, seconds: f64) {
    crate::test_support::play(rt, seconds);
}

#[test]
fn the_button_that_sent_an_answer_says_so_in_its_place() {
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
            };
            let terminal = ResourceId::local(1);
            rune::el()
                .w_full()
                .child(crate::ui::questions::panel(desk, &terminal, &ask, &t))
        },
        (480.0, 400.0),
        rune::Env::new(true, crate::test_support::SCALE),
    );
    run(&mut rt, 0.5);
    let owner = rt
        .state
        .inbox
        .questions
        .owner(&shown, &ask_id())
        .unwrap()
        .clone();
    let yes = owner.widget(Widget::Action("yes"));
    let no = owner.widget(Widget::Action("no"));
    let before = width(&rt, &yes);

    // Seed the answer on its way, as `answer_from` leaves it once scheduled:
    // this window has no server to schedule on.
    let from = yes.clone();
    rt.update(move |d, _| {
        let questions = &mut d.inbox.questions;
        questions.pending.insert(7, owner.clone());
        questions.status.insert(owner.clone(), SUBMITTING.into());
        questions.sent_from.insert(owner, from);
    });
    run(&mut rt, 0.05);
    assert_eq!(
        crate::ui::element(&rt, &yes).label.as_deref(),
        Some("Sending…")
    );
    assert!((width(&rt, &yes) - before).abs() < 0.5, "held at its width");
    assert_ne!(
        crate::ui::element(&rt, &no).label.as_deref(),
        Some("Sending…")
    );
    let spinner = format!("{yes}-sending");
    assert_eq!(
        opacity(&rt, &spinner),
        Some(0.0),
        "no spinner for a quick answer"
    );
    assert_eq!(opacity(&rt, "question-sending-slow"), Some(0.0));
    run(&mut rt, SHOW_AFTER + 0.3);
    assert!(
        opacity(&rt, &spinner).is_some_and(|o| o > 0.9),
        "then the spinner"
    );
    assert_eq!(
        opacity(&rt, "question-sending-slow"),
        Some(0.0),
        "no line yet"
    );
    run(&mut rt, SLOW_AFTER);
    assert!(
        opacity(&rt, "question-sending-slow").is_some_and(|o| o > 0.9),
        "a slow agent earns a line"
    );
    assert!(!crate::ui::shows(&rt, "ACP"), "no protocol names");
}

fn ask_id() -> String {
    "acp-question:1".into()
}
