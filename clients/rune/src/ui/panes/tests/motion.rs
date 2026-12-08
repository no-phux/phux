//! How panes move as the split tree changes: a split, a close, zoom and a
//! focus that moves, mid-flight and landed, and landed at once under
//! Reduce Motion.

use super::{leaf, split};
use crate::desk::Desk;
use crate::test_support::drive::{TICK, run_frames, settle};
use crate::test_support::terminal::Replica;
use phux_client_core::layout::{LayoutNode, SplitDir};
use phux_protocol::ids::ResourceId;
use rune::Runtime;

const SIZE: (f32, f32) = (1200.0, 700.0);

fn card(n: u32) -> String {
    crate::ui::element_keys::pane_card(&ResourceId::local(n))
}

/// A window showing `layout` over two terminals, the first with the
/// keyboard, at rest. Like the app's window, it lands what no input
/// caused unless the commit asks for motion, as `poll` does for what
/// arrives from the server.
fn stage(layout: LayoutNode, reduced: bool) -> (Replica, Runtime<Desk>) {
    let replica = Replica::new(80, 24, 2);
    let mut desk = replica.window();
    assert_eq!(
        desk.connection.status,
        phux_client_runtime::control::Status::Attached
    );
    replica.show(&mut desk);
    desk.connection
        .others
        .insert(ResourceId::local(2), Some(replica.views[1]));
    desk.connection.layout = Some(layout);
    let spec = rune::AppSpec::new("panes", SIZE, crate::test_support::window, crate::ui::view);
    let mut rt = rune::App::new(spec)
        .init(move || desk)
        .headless_runtime(SIZE, rune::Env::new(true, 2.0));
    rt.set_system_reduced_motion(reduced);
    settle(&mut rt);
    (replica, rt)
}

fn side_by_side() -> LayoutNode {
    split(SplitDir::Horizontal, leaf(1), leaf(2))
}

fn rect(rt: &Runtime<Desk>, key: &str) -> [f32; 4] {
    rt.presented(key).unwrap_or_else(|| panic!("no {key}")).0
}

fn opacity(rt: &Runtime<Desk>, key: &str) -> f32 {
    rt.presented(key).map_or(0.0, |(_, o)| o)
}

/// The scale card `n` draws at.
fn scale(rt: &Runtime<Desk>, n: u32) -> f32 {
    let key = card(n);
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key.as_str()))
        .map_or(0.0, |e| e.scale)
}

/// Strictly between `a` and `b`, a point clear of either.
fn between(x: f32, a: f32, b: f32) -> bool {
    x > a.min(b) + 0.5 && x < a.max(b) - 0.5
}

/// Change the layout as the server's echo does, then two frames in.
fn relayout(rt: &mut Runtime<Desk>, layout: LayoutNode) {
    rt.update(move |d, tx| {
        d.connection.layout = Some(layout);
        d.animate_arrivals(true, false, tx);
    });
    rt.frame(TICK);
    rt.frame(TICK * 3.0);
}

/// The same change, and only the first frame after it.
fn relayout_at_once(rt: &mut Runtime<Desk>, layout: LayoutNode) {
    rt.update(move |d, tx| {
        d.connection.layout = Some(layout);
        d.animate_arrivals(true, false, tx);
    });
    rt.frame(TICK);
}

#[test]
fn a_split_flies_the_pane_to_its_half_and_grows_the_new_one_in() {
    let (_replica, mut rt) = stage(leaf(1), false);
    let whole = rect(&rt, &card(1));
    relayout(&mut rt, side_by_side());
    let flying = rect(&rt, &card(1));
    assert!(
        between(flying[2], whole[2], whole[2] / 2.0),
        "the pane is on its way to its half: {flying:?} from {whole:?}"
    );
    assert!((opacity(&rt, &card(1)) - 1.0).abs() < 1e-3, "it never dims");
    let arriving = opacity(&rt, &card(2));
    assert!(
        arriving > 0.0 && arriving < 1.0,
        "the new pane grows in: {arriving}"
    );
    assert!(scale(&rt, 2) < 1.0, "from the enter scale");
    run_frames(&mut rt, 60);
    let landed = rect(&rt, &card(1));
    assert!(landed[2] < whole[2] / 2.0, "landed on its half: {landed:?}");
    assert!((opacity(&rt, &card(2)) - 1.0).abs() < 1e-3);
}

#[test]
fn a_closed_pane_fades_as_its_neighbour_takes_its_room() {
    let (_replica, mut rt) = stage(side_by_side(), false);
    let half = rect(&rt, &card(1));
    relayout(&mut rt, leaf(1));
    let growing = rect(&rt, &card(1));
    assert!(
        growing[2] > half[2] + 0.5,
        "the neighbour opens into the room: {growing:?} from {half:?}"
    );
    let leaving = opacity(&rt, &card(2));
    assert!(
        leaving > 0.0 && leaving < 1.0,
        "the closed pane fades: {leaving}"
    );
    assert!(
        (opacity(&rt, &card(1)) - 1.0).abs() < 1e-3,
        "its neighbour never dims"
    );
    run_frames(&mut rt, 60);
    assert!(rt.presented(&card(2)).is_none(), "and is gone");
    let whole = rect(&rt, &card(1));
    assert!(
        whole[2] > half[2] * 2.0,
        "the neighbour lands whole: {whole:?}"
    );
}

#[test]
fn zoom_grows_the_pane_to_the_stage_and_back() {
    let (_replica, mut rt) = stage(side_by_side(), false);
    let half = rect(&rt, &card(2));
    relayout(&mut rt, leaf(2));
    let zooming = rect(&rt, &card(2));
    assert!(zooming[2] > half[2] + 0.5, "zooming: {zooming:?}");
    run_frames(&mut rt, 60);
    let whole = rect(&rt, &card(2));
    assert!(
        between(zooming[2], half[2], whole[2]),
        "mid-flight: {zooming:?}"
    );
    relayout(&mut rt, side_by_side());
    let back = rect(&rt, &card(2));
    assert!(between(back[2], half[2], whole[2]), "unzooming: {back:?}");
    run_frames(&mut rt, 60);
    let landed = rect(&rt, &card(2));
    assert!(
        (landed[2] - half[2]).abs() < 0.5,
        "back in its half: {landed:?}"
    );
    assert!(
        (landed[0] - half[0]).abs() < 0.5,
        "and its place: {landed:?}"
    );
}

#[test]
fn reduce_motion_lands_a_split_a_close_and_zoom_at_once() {
    let (_replica, mut rt) = stage(leaf(1), true);
    let whole = rect(&rt, &card(1));
    relayout_at_once(&mut rt, side_by_side());
    let half = rect(&rt, &card(1));
    assert!(half[2] < whole[2] / 2.0, "split at once: {half:?}");
    let o = opacity(&rt, &card(2));
    assert!(
        (o - 1.0).abs() < 1e-3,
        "whole at once: {o} {:?}",
        rt.presented(&card(2))
    );
    relayout_at_once(&mut rt, leaf(2));
    assert!(rt.presented(&card(1)).is_none(), "closed at once");
    assert!(
        (rect(&rt, &card(2))[2] - whole[2]).abs() < 0.5,
        "zoomed at once"
    );
}

/// How strongly pane `n`'s focused edge shows over its resting one: 0
/// when it has none.
fn lit(rt: &Runtime<Desk>, n: u32) -> f32 {
    let card = format!("/{}/", card(n));
    (rt.elements().into_iter())
        .find(|e| e.key.as_deref() == Some("rim-focus") && e.path.contains(&card))
        .map_or(0.0, |e| e.opacity)
}

/// Focus moving to another pane, by a click here or by the server (a
/// pane closed elsewhere, `phux focus`), crossfades the focused edge from
/// one pane to the other on the stage's spring (it is wider, and a width
/// can't move), and lands it whole on the pane with the keyboard.
#[test]
fn focus_moving_crossfades_the_focused_edge_on_the_stage_spring() {
    for reduced in [false, true] {
        let (replica, mut rt) = stage(side_by_side(), reduced);
        assert_eq!((lit(&rt, 1), lit(&rt, 2)), (1.0, 0.0));
        let second = crate::desk::Shown {
            resource: ResourceId::local(2),
            view: Some(replica.views[1]),
        };
        rt.update(move |d, tx| {
            d.connection.shown = Some(second);
            d.animate_arrivals(true, false, tx);
        });
        rt.frame(TICK);
        rt.frame(TICK * 2.0);
        let (leaving, arriving) = (lit(&rt, 1), lit(&rt, 2));
        if reduced {
            assert_eq!((leaving, arriving), (0.0, 1.0), "at once");
            continue;
        }
        assert!(leaving > 0.0 && leaving < 1.0, "fading out: {leaving}");
        assert!(arriving > 0.0 && arriving < 1.0, "fading in: {arriving}");
        run_frames(&mut rt, 60);
        assert_eq!((lit(&rt, 1), lit(&rt, 2)), (0.0, 1.0), "landed");
    }
}

/// The paths `key` is drawn at: two while a copy of it fades out.
fn copies(rt: &Runtime<Desk>, key: &str) -> Vec<String> {
    (rt.elements().into_iter())
        .filter(|e| e.key.as_deref() == Some(key))
        .map(|e| e.path)
        .collect()
}

/// A zoom brings the pane's title row and unzoom takes it: the terminal
/// under it stays the one element, moving, never crossfading with a copy
/// of itself mounted a level up or down.
#[test]
fn the_title_row_coming_and_going_keeps_the_terminal_mounted() {
    let (_replica, mut rt) = stage(leaf(1), false);
    let grid = format!("grid-{}", ResourceId::local(1));
    let at = copies(&rt, &grid);
    assert_eq!(at.len(), 1);
    for zoomed in [Some(ResourceId::local(1)), None] {
        rt.update(move |d, tx| {
            d.connection.zoomed = zoomed;
            d.animate_arrivals(true, false, tx);
        });
        for _ in 0..30 {
            rt.frame(TICK);
            assert_eq!(copies(&rt, &grid), at, "one terminal, where it was");
            assert!((opacity(&rt, &grid) - 1.0).abs() < 1e-3, "never dims");
        }
    }
}
