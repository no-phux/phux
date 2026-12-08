//! The window itself resized: its corner dragged in and back out a step a
//! frame. The panes stay flush with its edge in every frame, with no spring
//! behind the hand, while the programs in them hear only a few sizes a
//! second (`desk::frame::coalesce`).

use phux_protocol::ids::ResourceId;
use rune::motion_gate::{AllowRow, Job, Recording};

use super::{SIZE, Stage, cell};
use crate::test_support::SCALE;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![cell("window/live-resize", live_resize)]
}

pub(super) fn allow() -> Vec<AllowRow> {
    Vec::new()
}

/// How far the right pane's card ends short of the window's right edge.
fn gap(s: &Stage, width: f32) -> f32 {
    let key = crate::ui::element_keys::pane_card(&ResourceId::local(2));
    let (rect, _) = s.run.rt.presented(&key).expect("the right pane");
    width - (rect[0] + rect[2])
}

/// The corner in by 160 by 80 points over three quarters of a second and
/// back out over as long, a frame at a time, then half a second at rest.
fn live_resize() -> Recording {
    let mut s = Stage::new(true);
    let (w, h) = SIZE;
    let rest = gap(&s, w);
    let frames = 180_u16;
    for frame in 1..=frames {
        let t = f32::from(frame) / f32::from(frames);
        let inward = 160.0 * (std::f32::consts::PI * t).sin();
        let width = w - inward;
        s.run.act("drag the corner", |rt| {
            rt.set_viewport((width, h - inward / 2.0), SCALE);
        });
        let off = gap(&s, width) - rest;
        assert!(
            off.abs() < 0.5,
            "frame {frame}: the pane is {off} pt off the window's edge"
        );
    }
    s.run.play(0.5);
    s.done()
}
