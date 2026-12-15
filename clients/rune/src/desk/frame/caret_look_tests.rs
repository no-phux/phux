//! The cursor's look from Settings: a bar's thickness, rounded corners,
//! and a glide between cells that Reduce Motion turns back into a jump.

use rune::Runtime;

use crate::desk::Desk;
use crate::test_support::terminal::Replica;
use crate::test_support::{SCALE, SIZE, app, window};

/// A focused pane whose program asked for a steady bar (DECSCUSR 6), at
/// the start of its first row, with `look` chosen in Settings.
fn bar(look: impl FnOnce(&mut Desk), reduced: bool) -> (Replica, Runtime<Desk>) {
    let mut replica = Replica::new(120, 40, 1);
    replica.feed("\x1b[6 q\x1b[H");
    let mut desk = window();
    replica.show(&mut desk);
    desk.focused = true;
    desk.connection.status = phux_client_runtime::control::Status::Attached;
    look(&mut desk);
    let mut rt = app(desk, SIZE, SCALE);
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    rt.frame(1.0);
    (replica, rt)
}

fn cursor(rt: &Runtime<Desk>) -> rune::ElementInfo {
    crate::ui::element(rt, "cursor")
}

#[test]
fn a_bar_takes_its_thickness_and_rounds_into_a_pill() {
    let (_replica, rt) = bar(|_| {}, false);
    let thin = cursor(&rt);
    assert!(
        (thin.rect[2] - 2.0 / SCALE).abs() < 1e-3,
        "two pixels: {:?}",
        thin.rect
    );
    assert!(thin.radius < 1e-3, "square");
    let (_replica, rt) = bar(
        |d| {
            d.settings.terminal.cursor_thickness = Some(3.0);
            d.settings.terminal.cursor_rounded = true;
        },
        false,
    );
    let thick = cursor(&rt);
    assert!(
        (thick.rect[2] - 3.0).abs() < 1e-3,
        "three points: {:?}",
        thick.rect
    );
    assert!(
        (thick.radius - 1.5).abs() < 1e-3,
        "a pill: {}",
        thick.radius
    );
}

/// Where the caret's row and its bar are drawn this frame.
fn drawn(rt: &Runtime<Desk>) -> [f32; 2] {
    let row = rt.presented("caret").expect("the caret").0;
    let bar = rt.presented("cursor").expect("its bar").0;
    [bar[0], row[1]]
}

/// The cursor jumps a row and some columns; `frames` later, where it is.
fn moved(rt: &mut Runtime<Desk>, replica: &mut Replica) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let from = drawn(rt);
    replica.feed("\x1b[6;30H");
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let between = drawn(rt);
    rt.frame(1.0);
    rt.frame(1.0);
    (from, between, drawn(rt))
}

type Look = fn(&mut Desk);

fn smooth(d: &mut Desk) {
    d.settings.terminal.cursor_smooth = true;
}

const fn plain(_: &mut Desk) {}

#[test]
fn a_smooth_cursor_glides_and_reduce_motion_jumps() {
    let (mut replica, mut rt) = bar(smooth, false);
    let (from, between, to) = moved(&mut rt, &mut replica);
    assert!(to[0] > from[0] && to[1] > from[1], "{from:?} to {to:?}");
    for axis in 0..2 {
        assert!(
            between[axis] > from[axis] && between[axis] < to[axis],
            "on its way: {between:?} from {from:?} to {to:?}"
        );
    }
    let looks: [(Look, bool); 2] = [(smooth, true), (plain, false)];
    for (look, reduced) in looks {
        let (mut replica, mut rt) = bar(look, reduced);
        let (_, between, to) = moved(&mut rt, &mut replica);
        assert_eq!(between, to, "a jump");
    }
}
