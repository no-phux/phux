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

/// Strictly between 0 and 1: a fraction on its way.
fn partway(x: f32) -> bool {
    x > 1e-3 && x < 1.0 - 1e-3
}

fn front(rt: &Runtime<Desk>) -> u64 {
    rt.state.toasts().front().expect("a toast").id
}

fn slot(id: u64) -> String {
    format!("toast-slot-{id}")
}

/// A new toast rises over the last, which fades where it stood, gone
/// before the new one has risen: their words never read over each other,
/// and nothing sinks back the way it came.
#[test]
fn a_new_toast_rises_over_the_last_which_fades_where_it_stood() {
    let mut rt = window(true, None, false);
    rt.update(|d, _| d.say(NoticeKind::Info, "Copied 3 lines"));
    settle(&mut rt);
    let first = front(&rt);
    let rest = at(&rt, &slot(first));
    rt.update(|d, _| d.say(NoticeKind::Info, "Copied 4 lines"));
    let second = front(&rt);
    assert_ne!(first, second, "a toast of its own");
    run_frames(&mut rt, 1);
    let rising = at(&rt, &slot(second));
    let old = element(&rt, &slot(first), true);
    assert!(partway(old.opacity), "the old one fades: {}", old.opacity);
    assert!(
        (old.rect[1] - rest[1]).abs() < 0.5,
        "where it stood: {:?} at {rest:?}",
        old.rect
    );
    settle(&mut rt);
    let landed = at(&rt, &slot(second));
    assert!(
        rising[1] > landed[1] + 0.5,
        "it rises: {rising:?} to {landed:?}"
    );
    // Dismissed (or expired), it fades where it is, as itself.
    rt.update(move |d, _| d.dismiss_toast(second));
    run_frames(&mut rt, 1);
    let going = element(&rt, &slot(second), true);
    assert!(
        partway(going.opacity) && (going.rect[1] - landed[1]).abs() < 0.5,
        "{going:?}"
    );
}

#[test]
fn under_reduce_motion_a_toast_lands_at_once() {
    let mut rt = window(true, None, false);
    rt.set_system_reduced_motion(true);
    rt.update(|d, _| d.say(NoticeKind::Info, "Copied 3 lines"));
    rt.frame(TICK);
    let first = at(&rt, &slot(front(&rt)));
    settle(&mut rt);
    assert_eq!(first, at(&rt, &slot(front(&rt))));
}

fn ask(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| d.pending = Some(Pending::Close(ResourceId::local(1))));
}

#[test]
fn the_question_pops_in_over_a_scrim_of_its_own_and_fades_away() {
    let mut rt = window(true, None, false);
    settle(&mut rt);
    ask(&mut rt);
    run_frames(&mut rt, 1);
    let card = element(&rt, "confirm-bar", false);
    // The scrim rides what holds it, which fades in as every modal does.
    let holder = element(&rt, "confirm", false);
    assert!(partway(card.scale), "the card grows in: {}", card.scale);
    assert!(
        partway(holder.opacity),
        "the scrim fades in: {}",
        holder.opacity
    );
    settle(&mut rt);
    let card = element(&rt, "confirm-bar", false);
    assert!((card.scale - 1.0).abs() < 1e-3 && (card.opacity - 1.0).abs() < 1e-3);
    rt.update(|d, _| d.pending = None);
    run_frames(&mut rt, 1);
    let going = element(&rt, "confirm", true);
    assert!(
        partway(going.opacity),
        "it fades on the pop's exit: {}",
        going.opacity
    );
    settle(&mut rt);
    assert!(rt.find("confirm-bar").is_none());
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

#[test]
fn the_inbox_slides_in_and_back_out_while_its_dim_fades() {
    let mut rt = window(true, None, true);
    settle(&mut rt);
    rt.update(|d, _| d.toggle_inbox());
    run_frames(&mut rt, 3);
    let sliding = at(&rt, "inbox");
    assert!(partway(element(&rt, "inbox-scrim", false).opacity));
    settle(&mut rt);
    let open = at(&rt, "inbox");
    assert!(
        sliding[0] > open[0] + 0.5,
        "in from the edge: {sliding:?} to {open:?}"
    );
    rt.update(|d, _| d.close_inbox());
    run_frames(&mut rt, 3);
    let leaving = element(&rt, "inbox", true);
    assert!(
        leaving.rect[0] > open[0] + 0.5,
        "back out to it: {:?}",
        leaving.rect
    );
    assert!(partway(element(&rt, "inbox-scrim", true).opacity));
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

/// A window whose title bar shows only under the pointer at its top.
fn hover_bar(reduced: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = false;
    desk.settings.title_bar = phux_config_core::rune::TitleBar::Hover;
    desk.settings.chrome.folded_tabs = false;
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), env);
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    rt
}

#[test]
fn the_hover_title_bar_drops_from_the_top_and_goes_back_up() {
    let mut rt = hover_bar(false);
    rt.pointer_move(600.0, 2.0);
    rt.frame(0.0);
    run_frames(&mut rt, 3);
    let dropping = element(&rt, "toolbar-band", false);
    assert!(partway(dropping.opacity), "fading up: {}", dropping.opacity);
    settle(&mut rt);
    let shown = at(&rt, "toolbar-band");
    assert!(
        dropping.rect[1] < shown[1] - 0.5,
        "from above: {:?} to {shown:?}",
        dropping.rect
    );
    rt.pointer_move(600.0, 400.0);
    rt.frame(0.0);
    run_frames(&mut rt, 3);
    let going = element(&rt, "toolbar-band", true);
    assert!(
        going.rect[1] < shown[1] - 0.5 && partway(going.opacity),
        "{going:?}"
    );
}

#[test]
fn under_reduce_motion_the_hover_title_bar_shows_at_once() {
    let mut rt = hover_bar(true);
    rt.pointer_move(600.0, 2.0);
    rt.frame(0.0);
    rt.frame(TICK);
    let shown = element(&rt, "toolbar-band", false);
    assert!(
        (shown.opacity - 1.0).abs() < 1e-3 && shown.rect[1].abs() < 0.5,
        "{shown:?}"
    );
}
