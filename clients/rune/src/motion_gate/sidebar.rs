//! The sidebar: folding and unfolding, sessions arriving and leaving,
//! agents changing state, a row picked, a group folding, a session dragged.

use phux_protocol::ids::ResourceId;
use rune::motion_gate::{AllowRow, Job, Recording, Run};

use super::{Stage, cell};
use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::test_support::server::{agent, pane, session, terminal_resources};
use crate::ui::element_keys;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("sidebar/fold-unfold", fold),
        cell("sidebar/session-arrives", session_arrives),
        cell("sidebar/session-leaves", session_leaves),
        cell("sidebar/agent-state", agent_state),
        cell("sidebar/row-picked", row_picked),
        cell("sidebar/group-folds", group_folds),
        cell("sidebar/session-dragged", session_dragged),
        cell("sidebar/edge-drag", edge_drag),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    vec![
        AllowRow::new(
            "fade-snap",
            "session-1",
            "sidebar/",
            "a session's new-terminal and fold buttons show the moment the \
             pointer is on its header, as AppKit's hover controls do; they \
             fade out as it leaves",
        )
        .max(4),
        AllowRow::new(
            "excursion",
            "disclosure",
            "sidebar/group-folds",
            "the fold's chevron turns a quarter, and its drawn box swings out \
             and back as it rotates",
        )
        .max(1),
        AllowRow::new(
            "reversal",
            "sidebar-row-@5-slot",
            "sidebar/session-leaves",
            "a session's rows shut as one block, bottom first, and the last \
             row's last trace (a tenth opaque, gone in a few frames) reports \
             its own height once its space has shut",
        )
        .max(1),
        AllowRow::new(
            "fade-snap",
            "sidebar-edge/#0",
            "sidebar/edge-drag",
            "the edge's ink shows the moment the pointer is on it, as every \
             hover in the window does and a pane divider's grip does; here \
             the press that takes hold is the hover",
        )
        .max(1),
    ]
}

fn fold() -> Recording {
    let mut s = Stage::new(false);
    s.press(Shortcut::ToggleSidebar, 1.0)
        .press(Shortcut::ToggleSidebar, 1.0);
    s.done()
}

/// A fourth session, `notes`, with one terminal, as the server reports it.
fn notes(d: &mut Desk) {
    let Some(topology) = d.connection.topology.as_mut() else {
        return;
    };
    let notes = session(4, "notes", 4);
    topology
        .panes
        .push(pane(8, &notes, "journal", Some("~/notes")));
    topology.sessions.push(notes);
    terminal_resources(topology);
}

/// Session `id` and its terminals gone, as the server reports it.
fn without(d: &mut Desk, id: u32) {
    let Some(topology) = d.connection.topology.as_mut() else {
        return;
    };
    topology.sessions.retain(|s| s.id != id);
    topology.panes.retain(|p| p.session_id != id);
    terminal_resources(topology);
}

fn session_arrives() -> Recording {
    let mut s = Stage::new(false);
    s.arrive(notes, 1.2);
    s.done()
}

fn session_leaves() -> Recording {
    let mut s = Stage::new(false);
    s.arrive(|d| without(d, 2), 1.2);
    s.done()
}

/// The server's word that terminal `id`'s agent is now `state`: it changes
/// what the row shows, so poll asks for motion (`observe`'s `reshaped`).
fn agent_now(s: &mut Stage, id: u32, state: &'static str, secs: f64) {
    s.arrive(
        move |d| {
            d.activities.apply(&agent(id, "claude", state), &[]);
        },
        secs,
    );
}

fn agent_state() -> Recording {
    let mut s = Stage::new(false);
    agent_now(&mut s, 1, "blocked", 0.8);
    agent_now(&mut s, 1, "done", 0.8);
    agent_now(&mut s, 1, "working", 0.8);
    s.done()
}

/// A click on a row of another session, then back on the one left,
/// against a server that streams it once asked: the selection fades
/// across sessions, as the grid swaps whole. (The switch stage's server
/// arranges no tabs, so a row of the session on screen would replace its
/// one pane; a tab picked within a session is `tabs/switch`.)
fn row_picked() -> Recording {
    let mut s = super::switch::stage(4);
    for id in [2, 1] {
        let row = element_keys::sidebar_row(&ResourceId::local(id));
        s.run.act(&format!("tap row {id}"), |rt| Run::tap(rt, &row));
        s.play(0.8);
        assert_eq!(
            s.run.rt.state.shown_resource(),
            Some(&ResourceId::local(id)),
            "row {id} opened"
        );
    }
    s.done()
}

/// Session 1's fold button, pointed at then pressed.
fn tap_fold(s: &mut Stage) {
    let Some((path, _)) = crate::ui::sidebar_session_fold(&s.run.rt.state, 1) else {
        panic!("the scene's view nests by session");
    };
    let key = element_keys::fold(&path);
    let header = element_keys::session_header(1);
    let ([x, y, w, h], _) = s.run.rt.presented(&header).expect("session 1's header");
    s.run
        .act("hover", |rt| rt.pointer_move(x + w / 2.0, y + h / 2.0));
    s.play(0.3);
    s.act("tap fold", |rt| Run::tap(rt, &key));
    s.play(0.8);
}

fn group_folds() -> Recording {
    let mut s = Stage::new(false);
    tap_fold(&mut s);
    tap_fold(&mut s);
    s.done()
}

/// Session 1's heading held and dragged down past the next session, a
/// move each frame as a mouse reports one, then let go.
fn session_dragged() -> Recording {
    let mut s = Stage::new(false);
    let heading = element_keys::select_session(1);
    let ([x, y, w, h], _) = s.run.rt.presented(&heading).expect("session 1's heading");
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    s.act("down", |rt| rt.pointer_down(x, y));
    let (frames, far) = (90_u8, 180.0);
    for i in 1..=frames {
        let dy = far * f32::from(i) / f32::from(frames);
        s.act("move", |rt| rt.pointer_move(x, y + dy));
    }
    s.play(0.3);
    s.act("up", |rt| rt.pointer_up(x, y + far));
    s.play(1.2);
    s.done()
}

/// The sidebar's edge held and eased out 120 pt and back to 60 pt over a
/// second and a quarter, the rail and the stage under the pointer each
/// frame; let go, then double-clicked back to the window's width.
fn edge_drag() -> Recording {
    let mut s = Stage::new(false);
    let (x, y) = s.run.rt.find("sidebar-edge").expect("the sidebar's edge");
    s.run.act("press the edge", |rt| rt.pointer_down(x, y));
    let mut at = x;
    for frame in 1..=150_u16 {
        let t = f32::from(frame) / 150.0;
        at = x + 120.0 * (std::f32::consts::PI * t).sin() + 60.0 * t * t;
        s.run.act("drag", |rt| rt.pointer_move(at, y));
    }
    s.run.act("release", |rt| rt.pointer_up(at, y));
    s.run.play(1.0);
    for click in ["click", "double-click"] {
        s.run.act(click, |rt| {
            rt.pointer_down(at, y);
            rt.pointer_up(at, y);
        });
    }
    s.run.play(1.5);
    s.done()
}
