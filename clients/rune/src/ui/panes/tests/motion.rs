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
    let mut desk = crate::test_support::window();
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

/// The focused pane's rim, as drawn.
fn rim(rt: &Runtime<Desk>, n: u32) -> rune::Color {
    let card = format!("/{}/", card(n));
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("rim") && e.path.contains(&card))
        .and_then(|e| e.border_color)
        .expect("a rim")
}

/// Focus moving to another pane, by a click here or by the server (a
/// pane closed elsewhere, `phux focus`), recolours both rims on the
/// stage's spring, and lands them exactly on the focused and resting
/// edges.
#[test]
fn focus_moving_recolours_the_rims_on_the_stage_spring() {
    for reduced in [false, true] {
        let (replica, mut rt) = stage(side_by_side(), reduced);
        let (lit, resting) = (rim(&rt, 1), rim(&rt, 2));
        assert_ne!(lit, resting);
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
        let (leaving, arriving) = (rim(&rt, 1), rim(&rt, 2));
        if reduced {
            assert_eq!((leaving, arriving), (resting, lit), "at once");
            continue;
        }
        assert!(
            leaving != lit && leaving != resting,
            "the old rim is between: {leaving:?}"
        );
        assert!(arriving != lit && arriving != resting, "{arriving:?}");
        run_frames(&mut rt, 60);
        assert_eq!((rim(&rt, 1), rim(&rt, 2)), (resting, lit), "landed");
    }
}
