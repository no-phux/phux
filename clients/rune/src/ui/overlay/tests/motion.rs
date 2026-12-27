//! How the overlays move: toasts that rise over one another and fade
//! where they stood, the question card that pops over its scrim, the Inbox drawer
//! that slides in and back out while its items close up, and the hover
//! title bar that drops from the top edge. Each is caught mid-flight,
//! then landed, and lands at once under Reduce Motion.

use phux_protocol::ids::ResourceId;
use rune::{ElementInfo, Runtime};

use super::window;
use crate::desk::{Desk, NoticeKind, Pending};
use crate::test_support::drive::{TICK, run_frames, settle};

/// Where `key` is drawn, the last frame.
fn at(rt: &Runtime<Desk>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("{key} is drawn"))
        .0
}

/// `key`'s element, staying or leaving.
fn element(rt: &Runtime<Desk>, key: &str, leaving: bool) -> ElementInfo {
    (rt.elements().into_iter())
        .find(|e| e.key.as_deref() == Some(key) && e.exiting == leaving)
        .unwrap_or_else(|| panic!("{key}, leaving: {leaving}"))
}

fn ask(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| d.pending = Some(Pending::Close(ResourceId::local(1))));
}

#[test]
fn under_reduce_motion_the_question_shows_at_once() {
    let mut rt = window(true, None, false);
    rt.set_system_reduced_motion(true);
    settle(&mut rt);
    ask(&mut rt);
    rt.frame(TICK);
    let card = element(&rt, "confirm-bar", false);
    assert!((card.scale - 1.0).abs() < 1e-3 && (card.opacity - 1.0).abs() < 1e-3);
}

/// Terminal `id`'s agent now in `state`.
fn now(rt: &mut Runtime<Desk>, id: u32, state: &'static str) {
    rt.update(move |d, _| {
        let event = crate::test_support::server::agent(id, "claude", state);
        d.activities.apply(&event, &[]);
    });
}

/// The element key of the Inbox item about terminal `id`.
fn item(rt: &Runtime<Desk>, id: u32) -> String {
    let items = rt.state.inbox_items();
    let item = items.iter().find(|item| {
        matches!(item, crate::inbox::Item::Terminal(w) if w.terminal == ResourceId::local(id))
    });
    crate::ui::inbox_item_key(item.expect("an item"))
}

#[test]
fn an_answered_item_closes_up_and_a_new_one_grows_in() {
    let mut rt = window(true, None, true);
    rt.update(|d, _| d.toggle_inbox());
    settle(&mut rt);
    let (first, second) = (item(&rt, 3), item(&rt, 4));
    let (above, below) = (at(&rt, &first), at(&rt, &second));
    assert!(below[1] > above[1], "{first} above {second}");
    now(&mut rt, 3, "working");
    // It fades where it stood, then its room closes.
    run_frames(&mut rt, 14);
    let rising = at(&rt, &second)[1];
    settle(&mut rt);
    let landed = at(&rt, &second)[1];
    assert!(
        landed < below[1] - 0.5,
        "the rest close up: {landed} from {}",
        below[1]
    );
    assert!(
        rising > landed + 0.5 && rising < below[1] - 0.5,
        "sliding: {rising}"
    );

    now(&mut rt, 1, "blocked");
    let new = item(&rt, 1);
    run_frames(&mut rt, 4);
    let growing = at(&rt, &new)[3];
    settle(&mut rt);
    let full = at(&rt, &new)[3];
    assert!(
        growing > 0.5 && growing < full - 0.5,
        "it grows in: {growing} of {full}"
    );
}

#[test]
fn under_reduce_motion_a_toast_lands_at_once() {
    let mut rt = window(true, None, false);
    rt.set_system_reduced_motion(true);
    rt.update(|d, _| d.say(NoticeKind::Info, "Copied 3 lines"));
    rt.frame(TICK);
    let first = at(&rt, "toast");
    settle(&mut rt);
    assert_eq!(first, at(&rt, "toast"));
}
