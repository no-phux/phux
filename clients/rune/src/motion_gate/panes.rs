//! Panes as the server rearranges them and a person works them: a split
//! arriving, a pane closing, zoom, the keyboard moving between panes, a
//! divider dragged and stepped, a trackpad scrolling and flung through
//! history, the caret blinking.

use phux_client_core::layout::{LayoutNode, SplitDir};
use phux_config_core::rune::MotionStyle;
use phux_protocol::ids::ResourceId;
use rune::motion_gate::{AllowRow, Job, Recording};
use rune::{GesturePhase, Key, KeyEvent, Mods, WheelEvent};

use super::{Stage, cell, tabs_of};
use crate::keys::Shortcut;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("panes/split-arrives", split_arrives),
        cell("panes/close-arrives", close_arrives),
        cell("panes/zoom", zoom),
        cell("panes/zoom-chord", zoom_chord),
        cell("panes/focus-moves", focus_moves),
        cell("panes/divider-drag", divider_drag),
        cell("panes/divider-keys", divider_keys),
        cell("panes/trackpad-history", trackpad_history),
        cell("panes/trackpad-fling", trackpad_fling),
        cell("panes/caret-blinks", caret_blinks),
        cell("panes/visible-bell", visible_bell),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    const GLIDE: &str = "panes/trackpad-history";
    const FLING: &str = "panes/trackpad-fling";
    vec![
        AllowRow::new(
            "jerk",
            "split-[]/pane-@1",
            "panes/split-arrives|panes/close-arrives|panes/zoom|panes/pinch-zoom",
            "the stage moves on the press springs (`motion::stage`), done in \
             about a tenth of a second: a pane growing or shrinking by half \
             the window sets off and stops at up to 74 pt a frame, which no \
             ease that short can do in steps of under 10 pt",
        )
        .max(42),
        AllowRow::new(
            "",
            "grid-@1/r",
            FLING,
            "coasting at up to 60 pt a frame, the viewport crosses several \
             rows a frame: a row comes into the clip whole and is a frame's \
             travel further on the next, or is gone past the edge, as a \
             flung list's rows are; the history's top and the live tail stop \
             it hard, with no elastic overscroll",
        )
        .max(109),
        AllowRow::new(
            "jerk",
            "pane-host-@1/#1/#0",
            FLING,
            "the grid's frame re-anchors a whole row each time the viewport \
             crosses one while the fingers flick it (as in trackpad-history)",
        )
        .max(11),
        AllowRow::new(
            "",
            "/caret",
            FLING,
            "the cursor is the live screen's: it goes with the first point \
             flung back and comes back with the live tail",
        )
        .max(2),
        AllowRow::new(
            "fade-snap",
            "divider-[]/#1/#0",
            "panes/divider-drag|panes/divider-keys",
            "the grip's strong ink shows the moment the pointer is on it, as \
             every hover in the window does (Rune lands a hover at once and \
             fades it out); here the press that takes hold is the hover",
        )
        .max(2),
        AllowRow::new(
            "jerk",
            "pane-host-@1/#1/#0",
            GLIDE,
            "the grid's frame re-anchors a whole row each time the viewport \
             crosses one; every row in it moves 3.5 pt a frame with the \
             fingers, the viewport's last row carried on as the fringe \
             (glide_tests pins both), and the frame's edges are clipped",
        )
        .max(40),
        AllowRow::new(
            "pop-out",
            "grid-@1/r",
            GLIDE,
            "a row scrolled past the viewport's edge goes with its last 1-2 pt \
             showing: the fingers' next 3.5 pt would have taken it out of \
             the clip anyway",
        )
        .max(30),
        AllowRow::new(
            "",
            "/caret",
            GLIDE,
            "the cursor is the live screen's: the replica's history frame \
             has none, so it goes with the first point scrolled back and \
             comes back with the live tail",
        )
        .max(2),
    ]
}

pub(super) fn one() -> LayoutNode {
    LayoutNode::Leaf(ResourceId::local(1))
}

pub(super) fn two(ratio: f32) -> LayoutNode {
    LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio,
        left: Box::new(one()),
        right: Box::new(LayoutNode::Leaf(ResourceId::local(2))),
    }
}

fn split_arrives() -> Recording {
    let mut s = Stage::with(true, |d| d.connection.layout = Some(one()));
    s.arrive(|d| d.connection.layout = Some(two(0.5)), 1.2);
    s.done()
}

fn close_arrives() -> Recording {
    let mut s = Stage::new(true);
    s.arrive(|d| d.connection.layout = Some(one()), 1.2);
    s.done()
}

fn zoom() -> Recording {
    let mut s = Stage::new(true);
    // What `refresh_layout` makes of the zoom: the one pane, its row kept.
    s.arrive(
        |d| {
            d.connection.zoomed = Some(ResourceId::local(1));
            d.connection.layout = Some(one());
        },
        1.0,
    )
    .arrive(
        |d| {
            d.connection.zoomed = None;
            d.connection.layout = Some(two(0.5));
        },
        1.0,
    );
    s.done()
}

/// The scene's two terminals side by side, stored as the session's one tab.
pub(super) fn side_by_side() -> Stage {
    Stage::arranged(&tabs_of(&[two(0.5)], 0))
}

/// Zoom as a person asks for it, by its chord, in and back out.
fn zoom_chord() -> Recording {
    let mut s = side_by_side();
    s.press(Shortcut::ZoomPane, 1.0)
        .press(Shortcut::ZoomPane, 1.0);
    s.done()
}

fn focus_moves() -> Recording {
    let mut s = side_by_side();
    s.press(Shortcut::FocusRight, 0.8)
        .press(Shortcut::FocusLeft, 0.8);
    s.done()
}

/// A program rings the bell in a pane on screen: its edge lights and goes
/// out (the poll puts it out; the live window has none, so the cell does).
fn visible_bell() -> Recording {
    let mut s = Stage::new(true);
    let policy = crate::alerts::Policy::default();
    s.arrive(
        |d| {
            d.inbox
                .alerts
                .bell
                .ring(&ResourceId::local(1), 0.0, &policy);
        },
        0.6,
    )
    .arrive(
        |d| {
            d.inbox.alerts.bell.settle(f64::MAX);
        },
        0.6,
    );
    s.done()
}

/// The divider under the pointer: pressed, dragged left and right a frame
/// at a time (the panes follow it exactly), released.
fn divider_drag() -> Recording {
    let mut s = side_by_side();
    let (x, y) = s.run.rt.find("divider-[]").expect("the divider");
    s.act("press the divider", |rt| rt.pointer_down(x, y));
    // A hand eases out and back: 160 pt left, then on to 80 pt right of
    // where it took hold, over a second and a quarter.
    let mut at = x;
    for frame in 1..=150_u16 {
        let t = f32::from(frame) / 150.0;
        at = x - 160.0 * (std::f32::consts::PI * t).sin() + 80.0 * t * t;
        s.act("drag", |rt| rt.pointer_move(at, y));
    }
    s.act("release", |rt| rt.pointer_up(at, y));
    s.play(1.0);
    s.done()
}

/// The divider focused by a click, then stepped by the arrows.
fn divider_keys() -> Recording {
    let mut s = side_by_side();
    let (x, y) = s.run.rt.find("divider-[]").expect("the divider");
    s.act("click the divider", |rt| {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    });
    s.play(0.5);
    for key in [Key::Right, Key::Right, Key::Left] {
        s.act(&format!("{key:?}"), |rt| {
            rt.key(KeyEvent {
                key,
                mods: Mods::default(),
            });
        });
        s.play(0.8);
    }
    s.done()
}

/// Two hundred lines of history.
pub(super) fn history() -> String {
    lines(200)
}

/// `count` numbered lines of history.
fn lines(count: u32) -> String {
    (1..=count).fold(String::new(), |mut s, n| {
        let _ = std::fmt::Write::write_fmt(&mut s, format_args!("line {n}\r\n"));
        s
    })
}

/// A trackpad's fingers scroll back into history a few points a frame,
/// lift, then scroll back down to the live tail.
fn trackpad_history() -> Recording {
    let mut s = Stage::printed(false, &history(), |_| {});
    let key = crate::ui::element_keys::pane_card(&ResourceId::local(1));
    let (x, y) = s.run.rt.find(&key).expect("the pane");
    for way in [1.0_f32, -1.0] {
        s.act("fingers down", |rt| {
            rt.wheel_event(trackpad(x, y, 0.0, GesturePhase::Began));
        });
        for _ in 0..60 {
            s.act("scroll", |rt| {
                rt.wheel_event(trackpad(x, y, way * 3.5, GesturePhase::Moved));
            });
        }
        s.act("fingers up", |rt| {
            rt.wheel_event(trackpad(x, y, 0.0, GesturePhase::Ended));
        });
        s.play(0.6);
    }
    s.done()
}

fn trackpad(x: f32, y: f32, dy: f32, phase: GesturePhase) -> WheelEvent {
    WheelEvent::new(0.0, dy).at(x, y).phase(phase).precise(true)
}

/// A trackpad flung up through a short history, as macOS sends it: the
/// fingers' few moves, their lift, then the system's coasting deltas
/// (`momentum`), each smaller than the last, running well past the top of
/// history; then flung back down past the live tail.
fn trackpad_fling() -> Recording {
    let mut s = Stage::printed(false, &lines(60), |_| {});
    let key = crate::ui::element_keys::pane_card(&ResourceId::local(1));
    let (x, y) = s.run.rt.find(&key).expect("the pane");
    for way in [1.0_f32, -1.0] {
        s.run.act("fingers down", |rt| {
            rt.wheel_event(trackpad(x, y, 0.0, GesturePhase::Began));
        });
        for _ in 0..20 {
            s.run.act("flick", |rt| {
                rt.wheel_event(trackpad(x, y, way * 12.0, GesturePhase::Moved));
            });
        }
        s.run.act("fingers up", |rt| {
            rt.wheel_event(trackpad(x, y, 0.0, GesturePhase::Ended));
        });
        let mut dy = 60.0_f32;
        for frame in 0..90 {
            let phase = match frame {
                0 => GesturePhase::Began,
                89 => GesturePhase::Ended,
                _ => GesturePhase::Moved,
            };
            s.run.act("coast", |rt| {
                rt.wheel_event(trackpad(x, y, way * dy, phase).momentum(true));
            });
            dy *= 0.955;
        }
        s.run.play(0.8);
    }
    s.done()
}

/// A program asks for a blinking cursor: it fades out and in a few times,
/// as the window's poll keeps its phase, and nothing around it moves.
fn caret_blinks() -> Recording {
    let mut s = Stage::printed(false, "\x1b[1 q", |d| {
        d.focused = true;
        d.connection.status = phux_client_runtime::control::Status::Attached;
    });
    blinking(&mut s, 360);
    // The window goes behind another: the cursor holds still, lit.
    s.run
        .act("window behind", |rt| rt.update(|d, _| d.focused = false));
    blinking(&mut s, 120);
    s.done()
}

/// `frames` frames at 120 Hz, each with the window's poll keeping the blink.
fn blinking(s: &mut Stage, frames: u32) {
    for _ in 0..frames {
        s.run.rt.update(|d, tx| {
            if let Some(client) = d.connection.client.clone() {
                d.blink(&client, tx);
            }
        });
        s.step();
    }
}

/// Under Reduce Motion (here the Off style, its pairs) a split lands in the
/// frame it arrives, the new pane's rim too, which would otherwise fly on
/// Rune's own springs (`ui::view`).
#[test]
fn a_split_lands_in_its_frame_under_reduce_motion() {
    let mut s = Stage::with(true, |d| d.connection.layout = Some(one()));
    s.run.rt.update(|d, _| d.settings.motion = MotionStyle::Off);
    s.play(0.5);
    s.arrive(|d| d.connection.layout = Some(two(0.5)), 1.0 / super::HZ);
    let rim = |s: &Stage| {
        let key = format!(
            "{}/rim",
            crate::ui::element_keys::pane_card(&ResourceId::local(2))
        );
        s.run.rt.presented(&key).expect("the new pane's rim")
    };
    let landed = rim(&s);
    s.play(1.0);
    let rested = rim(&s);
    let moved = landed
        .0
        .iter()
        .zip(rested.0)
        .any(|(a, b)| (a - b).abs() > 0.5);
    assert!(
        !moved && (landed.1 - rested.1).abs() < 1e-3,
        "{landed:?} then {rested:?}"
    );
}
