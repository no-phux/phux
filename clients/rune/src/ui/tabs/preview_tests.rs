//! The tab hover preview in a live window: it waits for a rest, goes with
//! the pointer or a press, and follows the pointer from tab to tab at once.

use std::error::Error;

use super::preview::KEY;
use crate::desk::Desk;
use crate::test_support::drive::{TICK, poll_at, run_frames};
use crate::test_support::tab;
use rune::Runtime;

type Tested = Result<(), Box<dyn Error>>;

/// A wide window with three tabs in the title bar, the first active;
/// with Reduce Motion when `still`.
fn strip(still: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = false;
    desk.connection.tabs.list = (0..3).map(|i| tab(i, i == 0)).collect();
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

fn at(rt: &Runtime<Desk>, key: &str) -> Result<(f32, f32), String> {
    rt.find(key).ok_or_else(|| format!("no {key}"))
}

/// The pointer onto `(x, y)`: the window hears it in its next frame,
/// at the clock of the poll before it.
fn hover(rt: &mut Runtime<Desk>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.frame(TICK);
}

/// The card, solid and laid out, if it shows.
fn card(rt: &Runtime<Desk>) -> Option<[f32; 4]> {
    rt.presented(KEY)
        .filter(|(_, opacity)| *opacity > 0.99)
        .map(|(rect, _)| rect)
}

#[test]
fn a_resting_pointer_previews_its_tab_and_the_next_one_at_once() -> Tested {
    let mut rt = strip(false);
    let (x1, y) = at(&rt, "tab-1")?;
    let (x2, _) = at(&rt, "tab-2")?;

    poll_at(&mut rt, 10.0);
    hover(&mut rt, x1, y);
    poll_at(&mut rt, 10.5);
    assert_eq!(rt.state.tab_preview(), None, "not before the rest is up");
    assert!(rt.presented(KEY).is_none());

    poll_at(&mut rt, 10.8);
    run_frames(&mut rt, 30);
    assert_eq!(rt.state.tab_preview(), Some([1; 16]), "the rest brings it");
    let shown = card(&rt).ok_or("the card shows")?;
    let [tx, ty, _, th] = crate::ui::element(&rt, "tab-1").rect;
    assert!(shown[1] >= ty + th, "under its tab: {shown:?}");
    assert!(
        (shown[0] - tx).abs() < 1.0,
        "at its leading edge: {shown:?}"
    );

    // Onto the next tab it follows at once, no second rest.
    rt.pointer_move(x2, y);
    rt.frame(TICK);
    assert_eq!(rt.state.tab_preview(), Some([2; 16]), "the next at once");
    let [nx, ..] = crate::ui::element(&rt, "tab-2").rect;
    run_frames(&mut rt, 2);
    let moved = card(&rt).ok_or("still shows")?;
    assert!((moved[0] - nx).abs() < 1.0, "under the next tab: {moved:?}");

    // Off the strip it goes.
    rt.pointer_move(x2, 400.0);
    run_frames(&mut rt, 60);
    assert_eq!(rt.state.tab_preview(), None);
    assert!(rt.presented(KEY).is_none(), "gone with the pointer");
    Ok(())
}

#[test]
fn a_replacement_tab_cannot_inherit_the_pending_preview() -> Tested {
    let mut rt = strip(true);
    let (x, y) = at(&rt, "tab-1")?;
    poll_at(&mut rt, 10.0);
    hover(&mut rt, x, y);
    poll_at(&mut rt, 10.5);
    // Same label and slot, different tab before the original dwell expires.
    rt.update(|d, _| d.connection.tabs.list[1].id = [9; 16]);
    poll_at(&mut rt, 10.8);
    assert_eq!(rt.state.tab_preview(), None);
    assert!(rt.presented(KEY).is_none());

    hover(&mut rt, x, 400.0);
    hover(&mut rt, x, y);
    // A stale shown id would warm the strip even though its card was hidden.
    poll_at(&mut rt, 11.3);
    assert_eq!(rt.state.tab_preview(), None, "the replacement must wait");
    assert!(rt.presented(KEY).is_none());
    poll_at(&mut rt, 11.6);
    assert_eq!(rt.state.tab_preview(), Some([9; 16]));
    assert!(card(&rt).is_some());
    Ok(())
}

#[test]
fn a_press_sends_the_preview_away_until_the_pointer_leaves() -> Tested {
    let mut rt = strip(false);
    let (x, y) = at(&rt, "tab-1")?;
    poll_at(&mut rt, 10.0);
    hover(&mut rt, x, y);
    poll_at(&mut rt, 11.0);
    assert_eq!(rt.state.tab_preview(), Some([1; 16]));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    poll_at(&mut rt, 12.0);
    poll_at(&mut rt, 13.0);
    run_frames(&mut rt, 60);
    assert_eq!(rt.state.tab_preview(), None, "the press sent it away");
    assert!(rt.presented(KEY).is_none());
    Ok(())
}

#[test]
fn resting_on_a_close_button_sends_the_preview_away() -> Tested {
    let mut rt = strip(false);
    let (x, y) = at(&rt, "tab-1")?;
    poll_at(&mut rt, 10.0);
    hover(&mut rt, x, y);
    poll_at(&mut rt, 11.0);
    assert_eq!(rt.state.tab_preview(), Some([1; 16]));
    run_frames(&mut rt, 30);
    assert!(card(&rt).is_some(), "the card shows before the close");
    let (close, y) = at(&rt, "tab-close-1")?;
    hover(&mut rt, close, y);
    run_frames(&mut rt, 4);
    assert_eq!(rt.state.tab_preview(), None, "the close sends it away");
    run_frames(&mut rt, 60);
    assert!(rt.presented(KEY).is_none(), "the card leaves");
    Ok(())
}

#[test]
fn under_reduce_motion_it_comes_and_goes_whole() -> Tested {
    let mut rt = strip(true);
    let (x, y) = at(&rt, "tab-1")?;
    poll_at(&mut rt, 10.0);
    hover(&mut rt, x, y);
    poll_at(&mut rt, 11.0);
    assert!(card(&rt).is_some(), "solid in the frame it comes");
    rt.pointer_move(x, 400.0);
    rt.frame(TICK);
    assert!(rt.presented(KEY).is_none(), "gone in the frame it goes");
    Ok(())
}

#[test]
fn no_preview_comes_once_previews_are_switched_off() -> Tested {
    let mut rt = strip(false);
    rt.update(|d, _| d.toggle_tab_previews());
    let (x1, y) = at(&rt, "tab-1")?;
    poll_at(&mut rt, 10.0);
    hover(&mut rt, x1, y);
    poll_at(&mut rt, 11.0);
    run_frames(&mut rt, 4);
    assert_eq!(card(&rt), None, "a rest on a tab shows nothing");
    Ok(())
}
