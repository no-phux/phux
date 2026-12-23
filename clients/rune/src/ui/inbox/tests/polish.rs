//! Selection, busy and touch polish for the Inbox.

use rune::Runtime;

use super::{Scene, fixture, prepare, press, settle_layout};
use crate::desk::{Desk, NoticeKind};
use crate::test_support::assert_no_typing;

fn words(rt: &Runtime<Desk>) -> Vec<String> {
    (rt.elements().into_iter())
        .filter_map(|element| element.text)
        .collect()
}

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
fn desktop_footer_hints_follow_the_picked_item_and_draft() {
    let (_, mut rt) = fixture((1100, 720), false, 1.0);
    prepare(&mut rt, Scene::Approval, false);
    let shown = words(&rt);
    assert!(shown.iter().any(|w| w == "approve"), "{shown:?}");
    assert!(shown.iter().any(|w| w == "deny"), "{shown:?}");
    assert!(
        !shown.iter().any(|w| w == "send" || w == "send or open"),
        "{shown:?}"
    );
    let index = (rt.state.inbox_items().iter())
        .position(|item| matches!(item, crate::inbox::Item::Terminal(_)))
        .expect("a waiting question");
    rt.update(|d, tx| d.pick_item(index, tx));
    settle_layout(&mut rt);
    let shown = words(&rt);
    assert!(shown.iter().any(|w| w == "open"), "{shown:?}");
    assert!(shown.iter().any(|w| w == "clear"), "{shown:?}");
    assert!(
        !shown.iter().any(|w| w == "approve" || w == "deny"),
        "{shown:?}"
    );
    rt.update(|d, _| {
        d.inbox.reply.insert("half an answer");
    });
    settle_layout(&mut rt);
    let shown = words(&rt);
    assert!(shown.iter().any(|w| w == "send"), "{shown:?}");
    assert!(
        !shown.iter().any(|w| w == "open" || w == "clear"),
        "{shown:?}"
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
