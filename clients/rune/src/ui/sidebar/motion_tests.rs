//! How the sidebar moves: folds that open and shut, rows that arrive and
//! leave, status marks that change, the selection that slides and rows
//! that lift as they are dragged. Each is caught mid-flight, then landed,
//! and lands at once under Reduce Motion.

use phux_client_runtime::control::{PaneDescriptor, SessionDescriptor};
use phux_protocol::ids::{ResourceId, SessionKey};
use rune::{Phase, Runtime};

use super::tests::listed;
use crate::desk::{Desk, Grab};
use crate::test_support::drive::{TICK, run_frames, settle};
use crate::ui::element_keys;

/// Where `key` is drawn and how opaque, the last frame.
fn at(rt: &Runtime<Desk>, key: &str) -> ([f32; 4], f32) {
    rt.presented(key)
        .unwrap_or_else(|| panic!("{key} is drawn"))
}

/// The slot a sidebar row of terminal `id` folds and lifts in.
fn row_slot(id: u32) -> String {
    format!("{}-slot", element_keys::sidebar_row(&ResourceId::local(id)))
}

/// Strictly between `a` and `b` points, either way round.
fn between(x: f32, a: f32, b: f32) -> bool {
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    x > lo + 0.5 && x < hi - 0.5
}

/// Strictly between 0 and 1: a fraction on its way.
fn partway(x: f32) -> bool {
    x > 1e-3 && x < 1.0 - 1e-3
}

/// Session 1's fold path, and whether it is folded.
fn fold(rt: &Runtime<Desk>) -> (String, bool) {
    crate::ui::sidebar_session_fold(&rt.state, 1).expect("the view nests by session")
}

fn toggle(rt: &mut Runtime<Desk>) {
    let (path, folded) = fold(rt);
    rt.update(move |d, _| d.toggle_fold(&path, folded));
}

#[test]
fn a_fold_shuts_and_opens_its_rows_on_the_list_spring() {
    let mut rt = listed(true);
    settle(&mut rt);
    let open = at(&rt, "sidebar-list").0[3];
    let row = at(&rt, &row_slot(2)).0[3];
    toggle(&mut rt);
    run_frames(&mut rt, 4);
    let shutting = at(&rt, "sidebar-list").0[3];
    settle(&mut rt);
    let shut = at(&rt, "sidebar-list").0[3];
    assert!(shut < open - row, "the rows went: {shut} of {open}");
    assert!(
        between(shutting, open, shut),
        "mid-fold: {shutting} between {open} and {shut}"
    );
    assert!(rt.find(&row_slot(2)).is_none());

    toggle(&mut rt);
    run_frames(&mut rt, 4);
    let growing = at(&rt, &row_slot(2)).0[3];
    assert!(
        between(growing, 0.0, row),
        "a row grows open: {growing} of {row}"
    );
    settle(&mut rt);
    assert!((at(&rt, &row_slot(2)).0[3] - row).abs() < 0.01);
    assert!((at(&rt, "sidebar-list").0[3] - open).abs() < 0.01);
}

/// The fold's chevron: its drawn box, which a quarter turn widens midway.
fn chevron(rt: &Runtime<Desk>) -> [f32; 4] {
    let header = element_keys::session_header(1);
    (rt.elements().into_iter())
        .find(|e| {
            e.key.as_deref() == Some("disclosure")
                && e.path.contains(&format!("{header}/#!fold-"))
                && !e.exiting
        })
        .expect("the fold's chevron")
        .rect
}

#[test]
fn the_folds_chevron_turns_rather_than_swapping() {
    let mut rt = listed(true);
    settle(&mut rt);
    let rest = chevron(&rt);
    toggle(&mut rt);
    run_frames(&mut rt, 3);
    let turning = chevron(&rt);
    assert!(
        turning[2] > rest[2] + 0.5,
        "turned partway: {turning:?} from {rest:?}"
    );
    settle(&mut rt);
    assert!(
        (chevron(&rt)[2] - rest[2]).abs() < 0.01,
        "a quarter turn keeps its box"
    );
}

#[test]
fn under_reduce_motion_a_fold_lands_at_once() {
    let mut rt = listed(true);
    rt.set_system_reduced_motion(true);
    settle(&mut rt);
    let row = at(&rt, &row_slot(2)).0[3];
    toggle(&mut rt);
    rt.frame(TICK);
    assert!(rt.find(&row_slot(2)).is_none(), "shut at once");
    toggle(&mut rt);
    rt.frame(TICK);
    assert!(
        (at(&rt, &row_slot(2)).0[3] - row).abs() < 0.01,
        "open at once"
    );
}

/// Terminal 5 joins session 1, or leaves it again.
fn fifth(rt: &mut Runtime<Desk>, there: bool) {
    rt.update(move |d, _| {
        let topology = d.connection.topology.as_mut().expect("a topology");
        if there {
            let mut pane = topology.panes[0].clone();
            pane.terminal_id = ResourceId::local(5);
            pane.name = Some("pane 5".to_owned());
            pane.title = Some("pane 5".to_owned());
            pane.is_focused = false;
            topology.panes.push(pane);
        } else {
            topology
                .panes
                .retain(|p| p.terminal_id != ResourceId::local(5));
        }
        crate::test_support::server::terminal_resources(topology);
    });
}

#[test]
fn a_new_terminal_grows_into_the_list_and_a_closed_one_closes_up() {
    let mut rt = listed(true);
    settle(&mut rt);
    let row = at(&rt, &row_slot(4)).0[3];
    fifth(&mut rt, true);
    run_frames(&mut rt, 4);
    let growing = at(&rt, &row_slot(5)).0[3];
    assert!(
        between(growing, 0.0, row),
        "it grows in: {growing} of {row}"
    );
    settle(&mut rt);
    assert!((at(&rt, &row_slot(5)).0[3] - row).abs() < 0.01);
    let with = at(&rt, "sidebar-list").0[3];

    fifth(&mut rt, false);
    run_frames(&mut rt, 4);
    let closing = at(&rt, "sidebar-list").0[3];
    settle(&mut rt);
    let without = at(&rt, "sidebar-list").0[3];
    assert!(
        between(closing, with, without),
        "{closing} between {with} and {without}"
    );
}

/// The state mark on terminal `id`'s row for the icon named `icon`.
fn mark(rt: &Runtime<Desk>, id: u32, icon: &str) -> Option<rune::ElementInfo> {
    let row = element_keys::sidebar_row(&ResourceId::local(id));
    (rt.elements().into_iter()).find(|e| {
        e.key.as_deref() == Some(icon) && e.path.contains(&row) && e.path.contains("state-badge")
    })
}

/// Terminal `id`'s agent now in `state`.
fn now(rt: &mut Runtime<Desk>, id: u32, state: &'static str) {
    rt.update(move |d, _| {
        let event = crate::test_support::server::agent(id, "claude", state);
        d.activities.apply(&event, &[]);
    });
}

/// The icon a state's mark draws.
fn icon_of(state: phux_design::State) -> &'static str {
    crate::ui::tokens_for(true, None)
        .status
        .state(state)
        .icon
        .name
}

#[test]
fn a_status_mark_crossfades_and_work_breathes() {
    use phux_design::State;
    let mut rt = listed(true);
    settle(&mut rt);
    let working = icon_of(State::Working);
    now(&mut rt, 4, "working");
    run_frames(&mut rt, 3);
    let fading = mark(&rt, 4, working).expect("the new mark").opacity;
    assert!(
        partway(fading),
        "it fades in on the recolour curve: {fading}"
    );
    // Past the crossfade, the pulse takes its opacity down and back.
    run_frames(&mut rt, 30);
    let mut seen = Vec::new();
    for _ in 0..120 {
        rt.frame(TICK);
        seen.push(mark(&rt, 4, working).expect("the mark").opacity);
    }
    let (low, high) = seen
        .iter()
        .fold((1.0_f32, 0.0_f32), |(l, h), o| (l.min(*o), h.max(*o)));
    let trough = crate::ui::tokens_for(true, None).motion.pulse.min_opacity;
    assert!(
        high > 0.99 && low < 0.9 && low >= trough - 0.01,
        "a pulse: {low}..{high}"
    );
}

/// Behind another window, work holds still: a pulse would keep a window
/// nobody is looking at drawing every frame. In front again, it breathes.
#[test]
fn work_breathes_only_while_the_window_has_focus() {
    use phux_design::State;
    let mut rt = listed(true);
    rt.update(|d, _| d.focused = false);
    settle(&mut rt);
    let working = icon_of(State::Working);
    now(&mut rt, 4, "working");
    run_frames(&mut rt, 30);
    for _ in 0..120 {
        rt.frame(TICK);
        let opacity = mark(&rt, 4, working).expect("the mark").opacity;
        assert!((opacity - 1.0).abs() < 1e-3, "still: {opacity}");
    }
    rt.update(|d, _| d.focused = true);
    run_frames(&mut rt, 2);
    let low = (0..120)
        .map(|_| {
            rt.frame(TICK);
            mark(&rt, 4, working).expect("the mark").opacity
        })
        .fold(1.0_f32, f32::min);
    assert!(low < 0.9, "it breathes again: {low}");
}

#[test]
fn needing_you_arrives_with_a_pop_then_holds_still() {
    use phux_design::State;
    let mut rt = listed(true);
    settle(&mut rt);
    let asking = icon_of(State::NeedsYou);
    now(&mut rt, 4, "blocked");
    run_frames(&mut rt, 3);
    let popping = mark(&rt, 4, asking).expect("the new mark").scale;
    assert!(partway(popping), "it grows in: {popping}");
    settle(&mut rt);
    let landed = mark(&rt, 4, asking).expect("the mark");
    assert!((landed.scale - 1.0).abs() < 1e-3 && (landed.opacity - 1.0).abs() < 1e-3);
    run_frames(&mut rt, 40);
    assert!(
        (mark(&rt, 4, asking).expect("the mark").opacity - 1.0).abs() < 1e-3,
        "no loop"
    );
}

#[test]
fn under_reduce_motion_a_status_mark_changes_at_once_and_holds_still() {
    use phux_design::State;
    let mut rt = listed(true);
    rt.set_system_reduced_motion(true);
    settle(&mut rt);
    let working = icon_of(State::Working);
    now(&mut rt, 4, "working");
    rt.frame(TICK);
    for _ in 0..60 {
        rt.frame(TICK);
        let opacity = mark(&rt, 4, working).expect("the mark").opacity;
        assert!((opacity - 1.0).abs() < 1e-3, "still: {opacity}");
    }
}

/// Shows terminal `id`, as choosing its row would.
fn show(rt: &mut Runtime<Desk>, id: u32) {
    rt.update(move |d, _| {
        d.connection.shown = Some(crate::desk::Shown {
            resource: ResourceId::local(id),
            view: None,
        });
    });
}

#[test]
fn the_selection_slides_from_row_to_row() {
    let mut rt = listed(true);
    show(&mut rt, 1);
    settle(&mut rt);
    let from = at(&rt, element_keys::SIDEBAR_SELECTION).0;
    // The row itself: its slot holds the room below it too.
    let to = at(&rt, &element_keys::sidebar_row(&ResourceId::local(3))).0;
    show(&mut rt, 3);
    run_frames(&mut rt, 3);
    let sliding = at(&rt, element_keys::SIDEBAR_SELECTION).0;
    assert!(
        between(sliding[1], from[1], to[1]),
        "{sliding:?} from {from:?} to {to:?}"
    );
    settle(&mut rt);
    let landed = at(&rt, element_keys::SIDEBAR_SELECTION).0;
    assert!((landed[1] - to[1]).abs() < 0.01 && (landed[3] - to[3]).abs() < 0.01);
    // The title keeps its weight, so selecting moves no words.
    let title = |rt: &Runtime<Desk>, id: u32| {
        let row = element_keys::sidebar_row(&ResourceId::local(id));
        (rt.elements().into_iter())
            .find(|e| e.key.as_deref() == Some("sidebar-resource-title") && e.path.contains(&row))
            .and_then(|e| e.text_style)
            .map(|s| s.weight)
    };
    assert_eq!(title(&rt, 3), title(&rt, 1));
}

/// Where row `id`'s title sits in the tree: its identity.
fn title_path(rt: &Runtime<Desk>, id: u32) -> String {
    let row = element_keys::sidebar_row(&ResourceId::local(id));
    (rt.elements().into_iter())
        .find(|e| e.key.as_deref() == Some("sidebar-resource-title") && e.path.contains(&row))
        .map_or_else(|| panic!("{row}'s title is drawn"), |e| e.path)
}

#[test]
fn the_selection_moving_keeps_every_rows_identity() {
    let mut rt = listed(true);
    show(&mut rt, 1);
    settle(&mut rt);
    let before = [title_path(&rt, 1), title_path(&rt, 3)];
    show(&mut rt, 3);
    run_frames(&mut rt, 2);
    let leaving: Vec<_> = (rt.elements().into_iter())
        .filter(|e| e.exiting && e.path.contains("sidebar-row-"))
        // The pill itself flies to its new row, where it takes its
        // stand-in's place.
        .filter(|e| !e.path.contains(element_keys::SIDEBAR_SELECTION))
        .filter(|e| !e.path.ends_with(crate::ui::rows::NO_SELECTION))
        .map(|e| e.path)
        .collect();
    assert!(leaving.is_empty(), "no row's content remounts: {leaving:?}");
    assert_eq!([title_path(&rt, 1), title_path(&rt, 3)], before);
}

#[test]
fn under_reduce_motion_the_selection_moves_at_once() {
    let mut rt = listed(true);
    rt.set_system_reduced_motion(true);
    show(&mut rt, 1);
    settle(&mut rt);
    show(&mut rt, 3);
    rt.frame(TICK);
    // The row itself: its slot holds the room below it too.
    let to = at(&rt, &element_keys::sidebar_row(&ResourceId::local(3))).0;
    let landed = at(&rt, element_keys::SIDEBAR_SELECTION).0;
    assert!((landed[1] - to[1]).abs() < 0.01, "{landed:?} at {to:?}");
}

/// Session `n` of two, named `s{n}`, with terminals `2n - 1` and `2n`.
fn session(n: u32) -> (SessionDescriptor, Vec<PaneDescriptor>) {
    let key = SessionKey::new([u8::try_from(n).unwrap_or_default(); 16]);
    let descriptor = SessionDescriptor {
        id: n,
        name: format!("s{n}"),
        attached_client_count: 1,
        keep_empty: true,
        created_at_unix_secs: 0,
        key,
        touched: None,
        lifetime: None,
        revision: None,
        members: 0,
        arrangement: None,
        awaiting_organization: false,
        project: None,
        project_link: None,
    };
    let panes = [2 * n - 1, 2 * n]
        .into_iter()
        .map(|id| PaneDescriptor {
            terminal_id: ResourceId::local(id),
            session_id: n,
            session_name: format!("s{n}"),
            cols: 80,
            rows: 24,
            title: Some(format!("pane {id}")),
            cwd: None,
            is_focused: id == 1,
            key: None,
            revision: None,
            name: Some(format!("pane {id}")),
            activation: None,
            exec: None,
            foreground: None,
            icon: None,
            unseen: None,
            ports: None,
            parent: None,
        })
        .collect();
    (descriptor, panes)
}

/// A window listing sessions `s1` and `s2`, two terminals each.
fn two_sessions(reduced: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (1100.0, 720.0),
        rune::Env::new(true, 1.0),
    );
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    let ((one, mut panes), (two, more)) = (session(1), session(2));
    panes.extend(more);
    let mut topology = crate::desk::topology(vec![one, two], panes);
    crate::test_support::server::terminal_resources(&mut topology);
    rt.update(move |d, _| d.connection.topology = Some(topology));
    settle(&mut rt);
    rt
}

fn header_slot(id: u32) -> String {
    format!("{}-slot", element_keys::session_header(id))
}

fn key(n: u8) -> SessionKey {
    SessionKey::new([n; 16]).expect("a key")
}

#[test]
fn a_dragged_session_lifts_under_the_pointer_and_the_next_steps_aside() {
    let mut rt = two_sessions(false);
    let one = at(&rt, &header_slot(1)).0;
    let two = at(&rt, &header_slot(2)).0;
    let press = [one[0] + one[2] / 2.0, one[1] + one[3] / 2.0];
    let over = [press[0], two[1] + two[3] / 2.0];
    let dy = over[1] - press[1];
    let grab = Grab::Session(key(1));
    rt.update(move |d, _| d.drag_at(grab, Phase::Down, press, false));
    rt.update(move |d, _| d.drag_at(grab, Phase::Move, over, false));
    assert_eq!(
        rt.state.connection.reorder.target(),
        Some(Grab::Session(key(2)))
    );
    rt.frame(TICK);
    let lifted = at(&rt, &header_slot(1)).0;
    assert!(
        (lifted[1] - (one[1] + dy)).abs() < 0.5,
        "follows the pointer: {lifted:?}"
    );
    let info = (rt.elements().into_iter())
        .find(|e| e.key.as_deref() == Some(header_slot(1).as_str()))
        .expect("the held session");
    assert!(info.raised, "over its neighbours");
    run_frames(&mut rt, 3);
    let stepping = at(&rt, &header_slot(2)).0[1];
    settle(&mut rt);
    let aside = at(&rt, &header_slot(2)).0[1];
    assert!(
        between(stepping, two[1], aside),
        "{stepping} on its way from {} to {aside}",
        two[1]
    );
    assert!(
        (aside - one[1]).abs() < 1.0,
        "it steps into the held one's place: {aside}"
    );
}

#[test]
fn under_reduce_motion_the_sessions_step_aside_at_once() {
    let mut rt = two_sessions(true);
    let one = at(&rt, &header_slot(1)).0;
    let two = at(&rt, &header_slot(2)).0;
    let press = [one[0] + one[2] / 2.0, one[1] + one[3] / 2.0];
    let over = [press[0], two[1] + two[3] / 2.0];
    let grab = Grab::Session(key(1));
    rt.update(move |d, _| d.drag_at(grab, Phase::Down, press, false));
    rt.update(move |d, _| d.drag_at(grab, Phase::Move, over, false));
    rt.frame(TICK);
    let aside = at(&rt, &header_slot(2)).0[1];
    assert!(
        (aside - one[1]).abs() < 1.0,
        "in the held one's place at once: {aside}"
    );
}

/// The sidebar folding away and back as a press moves it: the drawer
/// narrows, and the sidebar inside keeps its open width and rides the
/// drawer's edge, so its rows slide whole instead of reflowing.
#[test]
fn the_sidebar_slides_whole_with_its_drawer() {
    use crate::test_support::{GALLERY, SCALE, live, window};
    let mut rt = live::live(window(), GALLERY, rune::Env::new(true, SCALE));
    settle(&mut rt);
    let open = at(&rt, "sidebar-host").0[2];
    for _ in 0..2 {
        live::press(&mut rt, crate::keys::Shortcut::ToggleSidebar);
        run_frames(&mut rt, 4);
        let mid = at(&rt, "sidebar-host").0[2];
        assert!(between(mid, 0.0, open), "the drawer moves: {mid}");
        for _ in 0..12 {
            let (host, body) = (at(&rt, "sidebar-host").0, at(&rt, "sidebar-body").0);
            assert!((body[2] - open).abs() < 0.01, "kept open: {body:?}");
            let edges = (host[0] + host[2], body[0] + body[2]);
            assert!((edges.0 - edges.1).abs() < 0.5, "on the edge: {edges:?}");
            run_frames(&mut rt, 1);
        }
        settle(&mut rt);
    }
}
