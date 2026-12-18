//! Capture the current OpenCode frame without advancing the fixture clock.

use super::{Desk, Runtime, SCALE};

pub(super) fn snap(rt: &mut Runtime<Desk>, name: &str, what: &str) {
    frame(rt, "gallery", name, what);
}

pub(super) fn frame(rt: &mut Runtime<Desk>, family: &str, name: &str, what: &str) {
    let gpu = crate::test_support::gpu();
    rt.set_srgb_blend(true);
    let size = (
        crate::num::sat_u32(rt.viewport().0 * SCALE),
        crate::num::sat_u32(rt.viewport().1 * SCALE),
    );
    let pixels = crate::ui::offscreen_as_app(gpu, rt, size);
    assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
    crate::test_support::snap::frame(family, name, rt, size, &pixels, what);
}
