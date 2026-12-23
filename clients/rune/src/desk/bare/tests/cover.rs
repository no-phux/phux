//! What the scene's cover waits for (`Desk::bare_settled`).

use super::*;
use crate::test_support::terminal::Replica;

/// A window showing an 80x24 terminal that has drawn, as the terminal UI's
/// own pane: its session is the bare window's.
fn shown() -> (Replica, Desk) {
    let replica = Replica::durable(80, 24, 1);
    let mut desk = replica.window();
    replica.show(&mut desk);
    let session = (desk.connection.topology.as_ref())
        .and_then(|topology| topology.pane(&replica.terminal))
        .map(|pane| pane.session_id);
    let made = (desk.connection.topology.as_ref())
        .zip(session)
        .and_then(|(topology, id)| topology.session(id))
        .and_then(|session| session.key);
    assert!(made.is_some(), "the fixture keys its session");
    desk.bare = Some(Bare {
        key: made,
        epoch: desk.connection.view_epoch,
        ..Bare::test("tui", "work")
    });
    (replica, desk)
}

/// The points that fit exactly `cols` by `rows` cells.
fn area(desk: &Desk, cols: u16, rows: u16) -> [f32; 2] {
    let metrics = desk.metrics();
    [
        (f32::from(cols) + 0.5) * metrics.cell_w,
        (f32::from(rows) + 0.5) * metrics.cell_h,
    ]
}

#[test]
fn the_cover_holds_until_the_pane_is_drawn_at_the_size_the_window_fitted() {
    let (replica, mut desk) = shown();
    let pane = replica.terminal;
    assert!(desk.is_bare_pane(&pane));
    // Its frame is 80x24, the window has not laid it out: not yet.
    assert!(!desk.bare_settled(true));
    // Laid out at the chrome-less window's size, which the frame is not at.
    let wide = area(&desk, 213, 57);
    desk.connection.areas.insert(pane.clone(), wide);
    assert!(
        !desk.bare_settled(true),
        "a frame of another size stays covered"
    );
    // The frame is at the size the window fitted: show it.
    let exact = area(&desk, 80, 24);
    desk.connection.areas.insert(pane, exact);
    assert!(desk.bare_settled(true));
    assert!(
        !desk.bare_settled(false),
        "still inside: a leave has not landed"
    );
}

#[test]
fn the_cover_holds_while_the_session_is_made_and_while_it_ends() {
    let (replica, mut desk) = shown();
    let exact = area(&desk, 80, 24);
    desk.connection.areas.insert(replica.terminal, exact);
    for state in [
        State::Creating,
        State::Landing { listed: true },
        State::Leaving {
            chromeless: true,
            home: true,
        },
    ] {
        if let Some(bare) = &mut desk.bare {
            bare.state = state;
        }
        assert!(!desk.bare_settled(true), "{state:?}");
        assert!(!desk.bare_settled(false), "{state:?}");
    }
}

#[test]
fn out_of_it_the_cover_holds_until_the_panes_come_back_to_are_fitted() {
    let (replica, mut desk) = shown();
    let pane = replica.terminal;
    desk.retire_bare();
    assert!(
        desk.bare_settled(true),
        "a switch that was refused has landed"
    );
    // Drawn, at the size the nested terminal UI left it: not the size the
    // window fits it to, which has not come back yet.
    let wide = area(&desk, 213, 57);
    desk.connection.areas.insert(pane.clone(), wide);
    assert!(
        !desk.bare_settled(false),
        "a grid about to snap stays covered"
    );
    let before = desk.bare_cover_mark();
    let exact = area(&desk, 80, 24);
    desk.connection.areas.insert(pane.clone(), exact);
    assert!(desk.bare_settled(false), "home, and fitted");
    // A pane the window holds and does not lay out (another tab of a
    // slot) has no area to be fitted to, and is not waited for.
    let hidden = phux_protocol::ids::ResourceId::local(77);
    let view = desk.connection.shown.as_ref().and_then(|shown| shown.view);
    desk.connection.others.insert(hidden, view);
    assert!(desk.bare_settled(false), "a hidden tab holds nothing up");
    assert_ne!(desk.bare_cover_mark(), before, "worth another look");
    assert_eq!(desk.bare_cover_mark(), desk.bare_cover_mark());
    // A pane another client sizes never matches: it is not waited for.
    desk.connection.areas.insert(pane.clone(), wide);
    let phone = br#"{"client":9,"platform":"ios"}"#;
    if let Some(topology) = &mut desk.connection.topology {
        for listed in &mut topology.panes {
            listed.sized_by = phux_client_runtime::control::SizedBy::parse(phone);
        }
    }
    assert!(desk.sized_by(&pane).is_some());
    assert!(desk.bare_takes_sizes(), "just back");
    assert!(
        !desk.bare_settled(false),
        "the nested client on its way out is not another sizer"
    );
    desk.clock += 5.0;
    assert!(desk.bare_settled(false), "a client that stays is");
    desk.connection.shown = None;
    assert!(!desk.bare_settled(false), "nothing to show yet");
}
