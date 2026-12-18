//! How the strip moves: the selection slides, tabs keep their identity as
//! others come and go, and the tabs' own row grows open with the panes.

use super::*;
use crate::test_support::drive::{TICK, run_frames};
use crate::test_support::tab;
use phux_config_core::rune::TabBar;
use rune::Runtime;

/// A wide window with `count` tabs in the title bar, the first active,
/// settled; with Reduce Motion when `still`.
fn strip(count: u8, still: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = false;
    desk.connection.tabs.list = (0..count).map(|i| tab(i, i == 0)).collect();
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (1100.0, 600.0),
        rune::Env::new(false, 1.0),
    );
    rt.set_system_reduced_motion(still);
    for frame in 0..4 {
        rt.frame(f64::from(frame));
    }
    rt
}

fn slot(i: u8) -> String {
    element_keys::tab_slot(&[i; 16])
}

fn x(rt: &Runtime<Desk>, key: &str) -> f32 {
    rt.presented(key).unwrap_or_else(|| panic!("no {key}")).0[0]
}

fn between(v: f32, a: f32, b: f32) -> bool {
    v > a.min(b) + 0.5 && v < a.max(b) - 0.5
}

fn select(rt: &mut Runtime<Desk>, at: usize) {
    rt.update(move |d, _| {
        for (i, tab) in d.connection.tabs.list.iter_mut().enumerate() {
            tab.active = i == at;
        }
    });
}

#[test]
fn the_selection_slides_from_tab_to_tab_and_lands() {
    let mut rt = strip(3, false);
    let from = rt.presented("tab-selection").expect("the pill").0;
    assert_eq!(from[0], x(&rt, &slot(0)), "it sits under the active tab");
    let divider = format!("{}/line", element_keys::tab_divider(&[2; 16]));
    assert_eq!(rt.presented(&divider).expect("a divider").1, 1.0);
    select(&mut rt, 2);
    run_frames(&mut rt, 3);
    let mid = rt.presented("tab-selection").expect("the pill in flight").0;
    let fading = rt.presented(&divider).expect("a divider").1;
    assert!(fading > 0.0 && fading < 1.0, "the divider fades: {fading}");
    run_frames(&mut rt, 60);
    // The active tab takes its least width, so it lands where the tab is
    // now.
    let to = rt.presented(&slot(2)).expect("the third tab").0;
    assert!(between(mid[0], from[0], to[0]), "mid-flight: {mid:?}");
    let landed = rt.presented("tab-selection").expect("the pill").0;
    assert_eq!(landed[0], to[0], "it lands under the new tab");
    assert_eq!(landed[2], to[2]);
    assert_eq!(rt.presented(&divider).expect("a divider").1, 0.0);
}

#[test]
fn closing_a_tab_slides_the_next_into_its_place() {
    let mut rt = strip(3, false);
    let (gap, from) = (x(&rt, &slot(1)), x(&rt, &slot(2)));
    rt.update(|d, _| {
        d.connection.tabs.list.remove(1);
    });
    run_frames(&mut rt, 4);
    let mid = x(&rt, &slot(2));
    assert!(between(mid, gap, from), "mid-slide: {mid}, {gap}..{from}");
    // Addressed by its new place, the same tab, where its slot is.
    assert!((x(&rt, "tab-1") - mid).abs() < 0.5, "tab-1 rides its slot");
    let leaving = rt.presented(&slot(1)).expect("the closed tab, leaving").1;
    assert!(leaving < 1.0, "the closed tab shrinks out: {leaving}");
    run_frames(&mut rt, 60);
    assert!((x(&rt, &slot(2)) - gap).abs() < 0.5, "it lands in the gap");
    assert!(rt.presented(&slot(1)).is_none(), "the closed tab is gone");
}

#[test]
fn a_new_tab_grows_in() {
    let mut rt = strip(2, false);
    rt.update(|d, _| d.connection.tabs.list.push(tab(2, false)));
    run_frames(&mut rt, 3);
    let growing = rt.presented(&slot(2)).expect("the new tab").1;
    assert!(growing > 0.0 && growing < 1.0, "it grows in: {growing}");
    run_frames(&mut rt, 60);
    assert_eq!(rt.presented(&slot(2)).expect("the new tab").1, 1.0);
}

#[test]
fn under_reduce_motion_the_strip_lands_at_once() {
    let mut rt = strip(3, true);
    select(&mut rt, 2);
    run_frames(&mut rt, 1);
    let to = x(&rt, &slot(2));
    assert_eq!(x(&rt, "tab-selection"), to, "the selection lands at once");
    run_frames(&mut rt, 30);
    assert_eq!(x(&rt, &slot(2)), to, "and the tab with it");
    let gap = x(&rt, &slot(1));
    rt.update(|d, _| {
        d.connection.tabs.list.remove(1);
        d.connection.tabs.list.push(tab(3, false));
    });
    run_frames(&mut rt, 1);
    assert_eq!(x(&rt, &slot(2)), gap, "the next tab lands in the gap");
    assert!(rt.presented(&slot(1)).is_none(), "the closed tab is gone");
    assert_eq!(rt.presented(&slot(3)).expect("the new tab").1, 1.0);
}

/// A window whose tabs sit on their own row under the panes, with one tab.
fn bottom_bar(still: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = false;
    desk.settings.tab_bar = TabBar::Bottom;
    desk.connection.tabs.list = vec![tab(0, true)];
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (900.0, 500.0),
        rune::Env::new(false, 1.0),
    );
    rt.set_system_reduced_motion(still);
    for frame in 0..4 {
        rt.frame(f64::from(frame));
    }
    rt
}

fn second_tab(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| {
        d.connection.tabs.list.push(tab(1, false));
        d.note_tab_strip(false);
    });
}

#[test]
fn the_tabs_row_grows_open_and_the_panes_move_with_it() {
    let mut rt = bottom_bar(false);
    let height = |rt: &Runtime<Desk>, key: &str| rt.presented(key).expect(key).0[3];
    assert_eq!(height(&rt, "tab-bar-bottom"), 0.0, "one tab, no strip");
    let stage = height(&rt, "stage");
    second_tab(&mut rt);
    assert!(rt.state.tab_strip_moving(), "the panes ride the drawer");
    let open = crate::ui::tokens_for(true, None).space.titlebar_h;
    let mut seen = Vec::new();
    for _ in 0..60 {
        rt.frame(TICK);
        seen.push((height(&rt, "tab-bar-bottom"), height(&rt, "stage")));
    }
    let (bar, panes) = seen[4];
    assert!(between(bar, 0.0, open), "the row grows open: {seen:?}");
    assert!(
        between(panes, stage, stage - open),
        "the panes follow: {seen:?}"
    );
    // One spring: what the row takes, the panes give, every frame.
    for &(bar, panes) in &seen {
        assert!((bar + panes - stage).abs() < 1.0, "as one: {seen:?}");
    }
    let (bar, panes) = seen[seen.len() - 1];
    assert!((bar - open).abs() < 0.5 && (panes - (stage - open)).abs() < 0.5);
}

#[test]
fn under_reduce_motion_the_tabs_row_opens_at_once() {
    let mut rt = bottom_bar(true);
    second_tab(&mut rt);
    run_frames(&mut rt, 1);
    let open = crate::ui::tokens_for(true, None).space.titlebar_h;
    assert_eq!(rt.presented("tab-bar-bottom").expect("the row").0[3], open);
}

/// Where `key` is drawn: its centre across.
fn centre(rt: &Runtime<Desk>, key: &str) -> f32 {
    let [x, _, w, _] = rt.presented(key).unwrap_or_else(|| panic!("no {key}")).0;
    x + w / 2.0
}

/// The first tab held and carried `dx` across, a move a frame, as a mouse
/// reports one. Where the pointer took hold.
fn carry(rt: &mut Runtime<Desk>, dx: f32) -> (f32, f32) {
    let ([x, y, w, h], _) = rt.presented(&slot(0)).expect("the first tab");
    let (px, py) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_down(px, py);
    for step in 1..=10_u8 {
        rt.pointer_move(px + dx * f32::from(step) / 10.0, py);
        run_frames(rt, 1);
    }
    (px, py)
}

#[test]
fn a_dragged_tab_rides_the_pointer_and_the_tabs_it_passes_step_aside() {
    let mut rt = strip(3, false);
    let (first, second) = (x(&rt, &slot(0)), x(&rt, &slot(1)));
    let held = centre(&rt, &slot(0));
    let third = x(&rt, &slot(2));
    // Over the second tab: it steps into the room the held one left.
    let dx = second - first + 10.0;
    let (px, py) = carry(&mut rt, dx);
    let (lifted, passing) = (centre(&rt, &slot(0)), x(&rt, &slot(1)));
    assert!(
        (lifted - (held + dx)).abs() < 0.5,
        "under the pointer: {lifted} for {}",
        held + dx
    );
    assert!(between(passing, second, first), "stepping aside: {passing}");
    run_frames(&mut rt, 60);
    assert!(
        (x(&rt, &slot(1)) - first).abs() < 0.5,
        "by the held tab's width and the gap"
    );
    assert_eq!(x(&rt, &slot(2)), third, "a tab not passed stays");
    let divider = format!("{}/line", element_keys::tab_divider(&[2; 16]));
    assert_eq!(rt.presented(&divider).expect("a divider").1, 0.0);
    // Let go with no server to move it: it settles home, and so do they.
    rt.pointer_up(px + dx, py);
    run_frames(&mut rt, 3);
    let landing = x(&rt, &slot(0));
    assert!(between(landing, first + dx, first), "it lands: {landing}");
    run_frames(&mut rt, 60);
    assert!((x(&rt, &slot(0)) - first).abs() < 0.5);
    assert!((x(&rt, &slot(1)) - second).abs() < 0.5);
    assert_eq!(rt.presented(&divider).expect("a divider").1, 1.0);
}

#[test]
fn crowded_strip_accepts_a_notched_mouse_wheel_without_moving_new_tab() {
    let mut rt = strip(30, false);
    let add = centre(&rt, "tab-new");
    let (px, py) = rt.find("tab-0").unwrap();
    let start = x(&rt, &slot(0));
    rt.wheel_event(rune::WheelEvent::new(0.0, -160.0).at(px, py).notch(true));
    run_frames(&mut rt, 60);
    assert!(x(&rt, &slot(0)) < start - 100.0);
    assert_eq!(centre(&rt, "tab-new"), add);
    rt.wheel_event(rune::WheelEvent::new(0.0, 160.0).at(px, py).notch(true));
    run_frames(&mut rt, 60);
    assert!((x(&rt, &slot(0)) - start).abs() < 0.5);
}

#[test]
fn crowded_strip_scrolls_under_a_held_tab_and_stops_at_release() {
    let mut rt = strip(30, false);
    let [left, _, width, _] = rt.presented(Desk::TAB_STRIP).unwrap().0;
    let edge = left + width - 8.0;
    let start = x(&rt, &slot(29));
    let distance = edge - centre(&rt, &slot(0));
    let (_, py) = carry(&mut rt, distance);
    run_frames(&mut rt, 40);
    let end = x(&rt, &slot(29));
    assert!(
        end < start - 100.0,
        "the strip stayed at {end} from {start}"
    );
    let held = centre(&rt, &slot(0));
    assert!((held - edge).abs() < 16.0, "held {held}, edge {edge}");
    rt.pointer_up(edge, py);
    run_frames(&mut rt, 30);
    assert!((x(&rt, &slot(29)) - end).abs() < 1.0);
}

#[test]
fn only_the_active_close_offers_the_keyboard_shortcut() {
    let rt = strip(2, true);
    let help = |key| crate::ui::element(&rt, key).help.unwrap();
    assert_eq!(help("tab-close-1"), "Close tab");
    assert_ne!(help("tab-close-0"), "Close tab");
}

#[test]
fn classic_tabs_and_keyboard_activation_stay_on_the_selected_tab() {
    use crate::test_support::terminal::Replica;
    let replica = Replica::new(80, 24, 2);
    let mut desk = replica.window();
    replica.show(&mut desk);
    desk.sidebar_open = false;
    for i in 0..2_u8 {
        let mut item = tab(i, i == 0);
        item.resources.push(ResourceId::local(u32::from(i) + 1));
        desk.connection.tabs.list.push(item);
    }
    desk.connection.tabs.left_tab = Some([1; 16]);
    let mut rt = crate::test_support::app(desk, (900.0, 500.0), 1.0);
    run_frames(&mut rt, 4);
    assert!(rt.accessibility_action("tab-0", rune::accesskit::Action::Focus, None));
    rt.key(keys::plain(rune::Key::Home));
    run_frames(&mut rt, 3);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    rt.update(|d, _| d.toggle_classic_tabs());
    run_frames(&mut rt, 5);
    let (px, py) = rt.find("tab-0").unwrap();
    rt.pointer_down(px, py);
    rt.pointer_up(px, py);
    run_frames(&mut rt, 3);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    rt.update(|d, tx| d.shortcut(Shortcut::LastTab, tx));
    run_frames(&mut rt, 3);
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(2)));
    rt.update(|d, _| {
        d.toggle_classic_tabs();
        d.connection.tabs.list[0].active = false;
        d.connection.tabs.list[1].active = true;
    });
    run_frames(&mut rt, 30);
    let (px, py) = rt.find("tab-1").unwrap();
    rt.pointer_down(px, py);
    rt.pointer_up(px, py);
    run_frames(&mut rt, 3);
    assert_eq!(
        rt.state.shown_resource(),
        Some(&replica.terminal),
        "workspace clicks still go back"
    );
}

#[test]
fn under_reduce_motion_the_tabs_a_drag_passes_step_aside_at_once() {
    let mut rt = strip(3, true);
    let (first, second) = (x(&rt, &slot(0)), x(&rt, &slot(1)));
    carry(&mut rt, second - first + 10.0);
    assert!((x(&rt, &slot(1)) - first).abs() < 0.5, "in one frame");
}
