//! Selection, busy and touch polish for the Inbox.

use super::{Scene, fixture, prepare, press, settle_layout};
use crate::desk::NoticeKind;
use crate::test_support::assert_no_typing;

#[test]
fn phone_clear_all_clears_waiting_items_and_yields_to_the_receipt() {
    let (_, mut rt) = fixture((320, 568), true, 1.0);
    prepare(&mut rt, Scene::Question, false);
    let button = crate::ui::element(&rt, "inbox-clear-all");
    assert_eq!(button.role, "button");
    assert_eq!(button.label.as_deref(), Some("Clear all"));
    press(&mut rt, "inbox-clear-all", rune::TouchPhase::Ended);
    assert!(
        rt.state.inbox_items().is_empty(),
        "Clear all clears a phone's waiting rows"
    );

    let (_, mut rt) = fixture((320, 568), true, 1.0);
    prepare(&mut rt, Scene::Question, false);
    rt.update(|d, _| {
        d.say(NoticeKind::Info, "Answer sent; current draft kept.");
    });
    settle_layout(&mut rt);
    assert!(
        (rt.elements().iter()).all(|e| e.key.as_deref() != Some("inbox-clear-all")),
        "the receipt keeps its whole header line"
    );
    let receipt = crate::ui::element(&rt, "inbox-receipt-status");
    assert_eq!(receipt.visible, receipt.rect, "the receipt fits whole");
    assert!(
        !rt.state.inbox_items().is_empty(),
        "the receipt did not clear anything"
    );
}

#[test]
fn phone_busy_question_reports_busy_and_holds_its_chips() {
    let (client, mut rt) = fixture((320, 568), true, 1.0);
    prepare(&mut rt, Scene::Sending, false);
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    assert_eq!(rt.state.inbox.answers.len(), 1);
    assert!(
        rt.elements().iter().any(|e| e.role == "group" && e.busy),
        "the phone question card stays busy while its answer is on the way"
    );
    let key = format!("chip-{terminal}-Wait");
    let chip = crate::ui::element(&rt, &key);
    assert!(chip.disabled && !chip.focusable, "{chip:?}");
    let tree = rt.accessibility_json();
    let node = crate::ui::keyed(&tree, &key).expect("the chip");
    assert!(
        node["states"]
            .as_array()
            .unwrap()
            .iter()
            .any(|state| state == "disabled"),
        "{node}"
    );
    press(&mut rt, &key, rune::TouchPhase::Ended);
    assert_eq!(
        rt.state.inbox.answers.len(),
        1,
        "a disabled chip cannot answer again"
    );
    assert_no_typing(&client);
}
