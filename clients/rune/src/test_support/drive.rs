//! Driving a test window: how far a frame schedule settles it, a tap, and
//! where an element was drawn. Each settle says how far it goes; a check
//! takes the one its behavior needs, never a private copy.

use rune::Runtime;

use crate::desk::Desk;

/// One 60 Hz frame, in seconds.
pub(crate) const TICK: f64 = 1.0 / 60.0;

/// Let the window's transitions finish: five frames over 6.5 s.
pub(crate) fn settle(rt: &mut Runtime<Desk>) {
    for dt in [0.0, 0.5, 1.0, 2.0, 3.0] {
        rt.frame(dt);
    }
}

/// `n` frames, each `dt` seconds after the last.
pub(crate) fn settle_frames(rt: &mut Runtime<Desk>, n: u32, dt: f64) {
    for _ in 0..n {
        rt.frame(dt);
    }
}

/// `n` frames at the display's rate.
pub(crate) fn run_frames(rt: &mut Runtime<Desk>, n: u32) {
    settle_frames(rt, n, TICK);
}

/// The window's poll at `clock`, then one 60 Hz frame, as the window runs
/// them.
pub(crate) fn poll_at(rt: &mut Runtime<Desk>, clock: f64) {
    rt.update(|d, tx| {
        d.poll(clock, tx);
    });
    rt.frame(TICK);
}

/// Pull Sessions 60 points from the left edge. Leave finger 9 down.
pub(crate) fn pull_sessions(rt: &mut Runtime<Desk>) -> f32 {
    use rune::TouchPhase::{Moved, Started};
    let [_, top, _, height] = crate::ui::element(rt, "phone-spatial-stage").rect;
    let y = top + height / 2.0;
    rt.touch(9, Started, 4.0, y, 1.0);
    poll_at(rt, 1.0);
    rt.touch(9, Moved, 64.0, y, 1.016);
    poll_at(rt, 1.016);
    y
}

/// Two 60 Hz frames: a touch or a key lands and its view is rebuilt.
pub(crate) fn settle_ticks(rt: &mut Runtime<Desk>) {
    run_frames(rt, 2);
}

/// A second and a half at 60 Hz: a phone page's springs come to rest.
pub(crate) fn settle_springs(rt: &mut Runtime<Desk>) {
    run_frames(rt, 90);
}

/// Finish every animation, then two frames: a focus reveal commits its
/// scroll after layout, so the second frame draws it.
pub(crate) fn settle_animations(rt: &mut Runtime<Desk>) {
    rt.settle_all();
    settle_frames(rt, 2, 1.0);
}

/// [`settle_animations`], rebuilding after each layout pass as the app's
/// next tick does: a fixture has no frame hook, and a stage's geometry
/// mounts its pane before the pane's own layout sizes its card.
pub(crate) fn settle_layout(rt: &mut Runtime<Desk>) {
    rt.settle_all();
    rt.frame(1.0);
    for _ in 0..2 {
        rt.update(|_, _| {});
        rt.frame(1.0);
    }
}

/// Whether `inner` lies within `outer`, give or take half a point of
/// rounding.
pub(crate) fn within(inner: [f32; 4], outer: [f32; 4]) -> bool {
    (0..2).all(|axis| {
        inner[axis] >= outer[axis] - 0.5
            && inner[axis] + inner[axis + 2] <= outer[axis] + outer[axis + 2] + 0.5
    })
}

/// Assert [`within`].
pub(crate) fn inside(inner: [f32; 4], outer: [f32; 4]) {
    assert!(within(inner, outer), "{inner:?} outside {outer:?}");
}

/// Where `key` was drawn in the last frame.
pub(crate) fn rect(rt: &Runtime<Desk>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("missing {key}"))
        .0
}

/// A finger down on `key` at `at` seconds and lifted 50 ms later, the view
/// settling two ticks after each.
pub(crate) fn tap(rt: &mut Runtime<Desk>, key: &str, at: f64) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
    rt.touch(1, rune::TouchPhase::Started, x, y, at);
    settle_ticks(rt);
    rt.touch(1, rune::TouchPhase::Ended, x, y, at + 0.05);
    settle_ticks(rt);
}

/// Scroll `key` into view and assert its whole 44-point touch target shows
/// inside the window. Returns where it was laid out.
pub(crate) fn reveal(rt: &mut Runtime<Desk>, key: &str) -> [f32; 4] {
    rt.update(|_, tx| tx.scroll_into_view(key));
    settle_layout(rt);
    let element = crate::ui::element(rt, key);
    assert_touch_target(rt, key, element.visible);
    element.rect
}

pub(crate) fn assert_touch_target(rt: &Runtime<Desk>, key: &str, visible: [f32; 4]) {
    let [x, y, w, h] = visible;
    assert!(w >= 44.0 && h >= 44.0, "{key}: visible {w}×{h}");
    assert!(
        x >= 0.0 && x + w <= rt.viewport().0 + 0.5,
        "{key} fits width"
    );
    assert!(
        y >= 0.0 && y + h <= rt.viewport().1 + 0.5,
        "{key} fits height"
    );
}

/// A finger on `key`, [`reveal`]ed first, at 0.1 s, held two ticks, then
/// `finish`ed (lifted or cancelled) 50 ms later where it landed.
pub(crate) fn press(rt: &mut Runtime<Desk>, key: &str, finish: rune::TouchPhase) {
    reveal(rt, key);
    press_visible(rt, key, finish);
}

/// Press the target whose visible bounds the caller already checked.
pub(crate) fn press_visible(rt: &mut Runtime<Desk>, key: &str, finish: rune::TouchPhase) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
    rt.touch(1, rune::TouchPhase::Started, x, y, 0.1);
    settle_ticks(rt);
    rt.touch(1, finish, x, y, 0.15);
    settle_layout(rt);
}
