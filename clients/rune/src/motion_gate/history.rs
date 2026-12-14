//! History moved by a mouse wheel's notches, the page keys and the rail:
//! each eases a part of a row a frame through the glide a trackpad's
//! fingers take (`desk::mouse::ease`), never a row's jump, and the rail's
//! thumb follows it.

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
        cell("panes/rail-drag", rail_drag),
    ]
}

/// What a glide through history is, as `panes/trackpad-history` allows
/// it: the grid's frame re-anchors a row at a time under rows that move
/// evenly, and rows leave and enter at the viewport's clipped edges. A page
/// travels 23 rows in a third of a second, so its rows cross the edges
/// faster than a notch's, and a dragged rail's thumb moves several rows
/// for each of its points.
pub(super) fn allow() -> Vec<AllowRow> {
    const WHEEL: &str = "panes/wheel-history";
    const PAGE: &str = "panes/page-history";
    const EASED: &str = "panes/wheel-history|panes/page-history";
    let mut rows = vec![
        AllowRow::new(
            "jerk",
            "pane-host-@1/#1/#0",
            EASED,
            "the grid's frame re-anchors a whole row each time the view \
             crosses one; the rows in it move evenly along the wheel's \
             spring (ease_tests pins it), and the frame's edges are clipped",
        )
        .max(72),
        AllowRow::new(
            "excursion",
            "pane-host-@1/#1/#0",
            EASED,
            "the same frame, a part of a row up while the travel runs and \
             back to rest when it lands whole; Rune measures its vertical \
             center since rune#5239, and a page's travel carries that frame's \
             rows a page out and back",
        )
        .max(3),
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
    ];
    rows.extend(rail());
    rows
}

/// The rail's scrub, after four notches like `panes/wheel-history`'s.
fn rail() -> Vec<AllowRow> {
    const RAIL: &str = "panes/rail-drag";
    vec![
        AllowRow::new(
            "",
            "/caret",
            RAIL,
            "the live screen's cursor goes with the first notch back, as in \
             panes/wheel-history",
        )
        .max(1),
        AllowRow::new(
            "jerk",
            "pane-host-@1/#1/#0",
            RAIL,
            "the four notches into history first, as panes/wheel-history \
             allows them",
        )
        .max(14),
        AllowRow::new(
            "excursion",
            "pane-host-@1/#1/#0",
            RAIL,
            "the notches' grid frame, a part of a row up while they travel",
        )
        .max(2),
        AllowRow::new(
            "pop-out",
            "grid-@1/r",
            RAIL,
            "the scrub moves the rows evenly, about 30 pt a frame for the \
             thumb's 6 (overlay/tests/rail.rs pins the glide), so rows \
             leave the clipped edges with less of them showing than the \
             next frame would take",
        )
        .max(340),
        AllowRow::new(
            "appear-then-jump",
            "grid-@1/r",
            RAIL,
            "a row the scrub brings in at a clipped edge enters moving at \
             the scrub's speed",
        )
        .max(150),
        AllowRow::new(
            "jump",
            "grid-@1/r",
            RAIL,
            "where the drag starts or turns, the rows at the clipped edges \
             move one scrub step and leave",
        )
        .max(6),
        AllowRow::new(
            "pop-in",
            "grid-@1/r",
            RAIL,
            "at history's top and at the tail the scrub lands whole, and the \
             grid's frame re-anchors with its edge rows in place",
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

/// Four notches back into history, then the rail's thumb hovered, grabbed
/// and dragged a few points a frame to the top, held, dragged back down to
/// the live tail and let go.
fn rail_drag() -> Recording {
    let mut s = Stage::printed(false, &history(), |_| {});
    let (x, y, rows) = under(&s);
    for _ in 0..4 {
        s.run.act("notch", |rt| {
            let notch = WheelEvent::new(0.0, rows)
                .at(x, y)
                .precise(false)
                .notch(true);
            rt.wheel_event(notch);
        });
        s.run.play(0.1);
    }
    s.run.play(0.5);
    let key = format!("rail-{}", ResourceId::local(1));
    let (tx, ty) = s.run.rt.find(&key).expect("the thumb");
    s.run.act("onto the rail", |rt| rt.pointer_move(tx, ty));
    s.run.play(0.4);
    s.run.act("grab", |rt| rt.pointer_down(tx, ty));
    let mut at = ty;
    for way in [-1.0_f32, 1.0] {
        for _ in 0..90 {
            at += way * 6.0;
            s.run.act("drag", |rt| rt.pointer_move(tx, at));
        }
        s.run.play(0.3);
    }
    s.run.act("let go", |rt| rt.pointer_up(tx, at));
    s.run.play(0.6);
    s.done()
}
