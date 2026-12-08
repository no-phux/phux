//! History moved by a mouse wheel's notches and the page keys: each eases
//! a part of a row a frame through the glide a trackpad's fingers take
//! (`desk::mouse::ease`), never a row's jump.

use phux_protocol::ids::ResourceId;
use rune::WheelEvent;
use rune::motion_gate::{AllowRow, Job, Recording};

use super::panes::history;
use super::{Stage, cell};
use crate::keys::Shortcut;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("panes/wheel-history", wheel_history),
        cell("panes/page-history", page_history),
    ]
}

/// What a glide through history is, as `panes/trackpad-history` allows
/// it: the grid's frame re-anchors a row at a time under rows that move
/// evenly, and rows leave and enter at the viewport's clipped edges. A page
/// travels 23 rows in a third of a second, so its rows cross the edges
/// faster than a notch's.
pub(super) fn allow() -> Vec<AllowRow> {
    const WHEEL: &str = "panes/wheel-history";
    const PAGE: &str = "panes/page-history";
    const EASED: &str = "panes/wheel-history|panes/page-history";
    vec![
        AllowRow::new(
            "jerk",
            "pane-host-@1/#0/#0",
            EASED,
            "the grid's frame re-anchors a whole row each time the view \
             crosses one; the rows in it move evenly along the wheel's \
             spring (ease_tests pins it), and the frame's edges are clipped",
        )
        .max(72),
        AllowRow::new(
            "excursion",
            "pane-host-@1/#0/#0",
            EASED,
            "the same frame, a part of a row up while the travel runs and \
             back to rest when it lands whole",
        )
        .max(2),
        AllowRow::new(
            "pop-out",
            "grid-@1/r",
            WHEEL,
            "a row scrolled past the viewport's edge goes with its last few \
             points showing: the travel's next frame would have taken it out \
             of the clip anyway; twelve notches of three rows",
        )
        .max(40),
        AllowRow::new(
            "pop-out",
            "grid-@1/r",
            PAGE,
            "rows scrolled past the viewport's edge, four pages of them, \
             each going with less of it showing than the page's next frame \
             would take",
        )
        .max(160),
        AllowRow::new(
            "appear-then-jump",
            "grid-@1/r",
            PAGE,
            "a row a page brings in from history's clipped edge enters \
             moving at the page's speed, as a browser's paged rows do",
        )
        .max(34),
        AllowRow::new(
            "",
            "/caret",
            EASED,
            "the cursor is the live screen's: the replica's history frame \
             has none, so it goes with the first part of a row scrolled \
             back and comes back with the live tail",
        )
        .max(4),
    ]
}

/// The pane's middle, and a notch's three rows in points.
fn under(s: &Stage) -> (f32, f32, f32) {
    let key = crate::ui::element_keys::pane_card(&ResourceId::local(1));
    let (x, y) = s.run.rt.find(&key).expect("the pane");
    (x, y, 3.0 * s.run.rt.state.metrics().cell_h)
}

/// Six notches back into history a tenth of a second apart, a rest, then
/// six back down to the live tail.
fn wheel_history() -> Recording {
    let mut s = Stage::printed(false, &history(), |_| {});
    let (x, y, rows) = under(&s);
    for way in [1.0_f32, -1.0] {
        for _ in 0..6 {
            s.run.act("notch", |rt| {
                let notch = WheelEvent::new(0.0, way * rows)
                    .at(x, y)
                    .precise(false)
                    .notch(true);
                rt.wheel_event(notch);
            });
            s.run.play(0.1);
        }
        s.run.play(0.5);
    }
    s.done()
}

/// Page Up twice, then Page Down twice, each let land. They have no
/// chord until `[rune.keys]` binds one, so the command runs as a bound
/// chord or the palette runs it.
fn page_history() -> Recording {
    let mut s = Stage::printed(false, &history(), |_| {});
    for action in [
        Shortcut::ScrollPageUp,
        Shortcut::ScrollPageUp,
        Shortcut::ScrollPageDown,
        Shortcut::ScrollPageDown,
    ] {
        s.run.act(&format!("{action:?}"), |rt| {
            rt.update(|d, tx| d.shortcut(action, tx));
        });
        s.run.play(0.6);
    }
    s.done()
}
