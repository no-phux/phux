//! How a desktop category switch moves: the rail's selection slides, and
//! the page fades through to the next, which opens at its top.

use super::{Category, Desk, Runtime, rect};
use crate::test_support::drive::{run_frames, settle_frames};

const APPEARANCE: &str = "settings-content-appearance";
const TERMINAL: &str = "settings-content-terminal";

/// Settings open in a whole window, whose tokens follow Reduce Motion.
fn desktop(still: bool) -> Runtime<Desk> {
    let desk = crate::test_support::settings_window();
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), env);
    rt.set_system_reduced_motion(still);
    settle_frames(&mut rt, 3, 1.0);
    rt
}

fn pick(rt: &mut Runtime<Desk>, category: Category) {
    rt.update(move |d, _| d.settings_category(category));
}

fn opacity(rt: &Runtime<Desk>, key: &str) -> Option<f32> {
    rt.presented(key).map(|(_, opacity)| opacity)
}

fn between(v: f32, a: f32, b: f32) -> bool {
    v > a.min(b) + 0.01 && v < a.max(b) - 0.01
}

/// The selection slides; the page it leaves is gone before the next
/// shows, so their words never read over each other.
#[test]
fn a_category_switch_fades_through_its_page_and_slides_the_selection() {
    let mut rt = desktop(false);
    assert_eq!(rt.state.settings_scroller(), APPEARANCE);
    let from = rect(&rt, "settings-rail-selection")[1];
    assert_eq!(from, rect(&rt, Category::Appearance.key())[1]);
    let to = rect(&rt, Category::Terminal.key())[1];
    pick(&mut rt, Category::Terminal);
    let (mut left, mut came) = (false, false);
    for frame in 0..60 {
        if frame == 3 {
            let mid = rect(&rt, "settings-rail-selection")[1];
            assert!(between(mid, from, to), "mid-flight: {mid}, {from}..{to}");
        }
        let leaving = opacity(&rt, APPEARANCE).unwrap_or(0.0);
        let coming = opacity(&rt, TERMINAL).unwrap_or(0.0);
        assert!(
            leaving < 0.01 || coming < 0.01,
            "both pages show: {leaving}, {coming}"
        );
        left |= between(leaving, 0.0, 1.0);
        came |= between(coming, 0.0, 1.0);
        run_frames(&mut rt, 1);
    }
    assert!(left && came, "each page fades, out then in");
    assert_eq!(
        rect(&rt, "settings-rail-selection")[1],
        to,
        "it lands on Terminal"
    );
    assert!(opacity(&rt, APPEARANCE).is_none(), "the old page is gone");
    assert_eq!(opacity(&rt, TERMINAL), Some(1.0));
}

#[test]
fn a_category_opens_at_its_top() {
    let mut rt = desktop(false);
    let top = rect(&rt, "settings-preview")[1];
    let [x, y, w, h] = rect(&rt, APPEARANCE);
    rt.wheel(x + w / 2.0, y + h / 2.0, -200.0);
    settle_frames(&mut rt, 2, 1.0);
    assert!(rect(&rt, "settings-preview")[1] < top - 1.0, "scrolled");
    pick(&mut rt, Category::Terminal);
    settle_frames(&mut rt, 2, 1.0);
    pick(&mut rt, Category::Appearance);
    settle_frames(&mut rt, 2, 1.0);
    assert_eq!(rect(&rt, "settings-preview")[1], top, "back at its top");
}

#[test]
fn under_reduce_motion_a_category_switch_lands_at_once() {
    let mut rt = desktop(true);
    pick(&mut rt, Category::Terminal);
    run_frames(&mut rt, 1);
    assert_eq!(
        rect(&rt, "settings-rail-selection")[1],
        rect(&rt, Category::Terminal.key())[1]
    );
    assert!(opacity(&rt, APPEARANCE).is_none(), "the old page is gone");
    assert_eq!(opacity(&rt, TERMINAL), Some(1.0));
}
