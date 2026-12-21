//! Which window takes a size back (`desk::frame::converge`): the one in
//! use, and never one that is only looking on.

use phux_client_runtime::Client;
use rune::Runtime;
use std::sync::Arc;

use super::converge::{
    another_client_resizes, desktop, frames, sent_for, server_grid, sizer, wanted,
};
use super::refit::resizes;
use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;
type Window = (Arc<Client>, Runtime<Desk>);

/// The server answers every size the window sent: nothing is owed.
fn at_rest(client: &Client, rt: &mut Runtime<Desk>) -> Outcome {
    for n in 1..=3 {
        server_grid(client, n, 2, wanted(rt, n)?)?;
    }
    frames(rt, 3);
    assert!(resizes(client).is_empty(), "at its own sizes: at rest");
    Ok(())
}

/// A desktop window at rest on its own sizes, whose pane 1 another client
/// then sized and left: the server holds that client's size, and no
/// record of a sizer.
fn left_at_another_size(focused: bool) -> Result<Window, Box<dyn std::error::Error>> {
    let (client, mut rt) = desktop();
    at_rest(&client, &mut rt)?;
    another_client_resizes(&client, &mut rt, 3, (40, 10))?;
    rt.update(|desk, _| desk.focused = focused);
    sizer(&client, 1, false)?;
    frames(&mut rt, 20);
    Ok((client, rt))
}

#[test]
fn a_window_that_is_not_in_use_leaves_a_lost_size_until_it_is_used() -> Outcome {
    // The keyboard is in another window: the nested terminal UI's sizer
    // record is withdrawn, and this one only looks on.
    let (client, mut rt) = left_at_another_size(false)?;
    let want = wanted(&rt, 1)?;
    assert!(
        resizes(&client).is_empty(),
        "an idle window does not take the size"
    );
    // The keyboard comes to it: no key, no click in the pane.
    rt.update(|desk, _| desk.focused = true);
    frames(&mut rt, 3);
    assert_eq!(
        resizes(&client),
        [(id(1), want.0, want.1)],
        "used, it takes its size back by itself"
    );
    Ok(())
}

#[test]
fn the_window_in_use_takes_a_lost_size_back_at_once() -> Outcome {
    let (client, rt) = left_at_another_size(true)?;
    let want = wanted(&rt, 1)?;
    assert_eq!(resizes(&client), [(id(1), want.0, want.1)]);
    Ok(())
}

#[test]
fn a_phone_is_in_use_only_for_a_while_after_it_was_used() {
    let (_client, mut rt) = fixture(true);
    let desk = &mut rt.state;
    assert!(desk.focused, "in the foreground");
    desk.clock += 60.0;
    assert!(!desk.in_use(), "lying on the desk");
    desk.reclaim_fits();
    assert!(desk.in_use(), "typed on");
    desk.clock += 60.0;
    assert!(!desk.in_use(), "and put down again");
}

#[test]
fn a_server_that_names_no_sizer_gets_no_size_without_input() -> Outcome {
    // Without the records a lost size and a driven one look alike: two
    // windows in use would send theirs in turn for ever.
    let (client, mut rt) = fixture(false);
    rt.poll = Some(Desk::poll);
    rt.frame(0.01);
    resizes(&client);
    at_rest(&client, &mut rt)?;
    let want = wanted(&rt, 1)?;
    server_grid(&client, 1, 3, (50, 12))?;
    frames(&mut rt, 20);
    assert!(resizes(&client).is_empty(), "it may be another's to size");
    rt.update(|desk, _| desk.reclaim_fits());
    assert_eq!(resizes(&client), [(id(1), want.0, want.1)]);
    Ok(())
}

#[test]
fn a_pane_coming_back_on_screen_follows_the_client_driving_it() -> Outcome {
    let (client, mut rt) = desktop();
    let want = wanted(&rt, 2)?;
    // A phone is typing in pane 2, at its own size.
    sizer(&client, 2, true)?;
    server_grid(&client, 2, 2, (40, 10))?;
    frames(&mut rt, 3);
    // Zooming pane 1 takes pane 2 off screen; unzooming brings it back.
    for _ in 0..2 {
        rt.update(|desk, _| desk.toggle_zoom());
        frames(&mut rt, 4);
    }
    assert!(rt.state.view_of(&id(2)).is_some(), "back on screen");
    assert!(
        sent_for(&client, 2).is_empty(),
        "the size stays the phone's"
    );
    rt.update(|desk, _| desk.reclaim_fits());
    assert_eq!(
        sent_for(&client, 2),
        [(id(2), want.0, want.1)],
        "until this window is used"
    );
    Ok(())
}

#[test]
fn a_window_back_from_its_terminal_ui_takes_the_sizes_at_once() -> Outcome {
    let (client, mut rt) = desktop();
    let want = wanted(&rt, 2)?;
    // The nested terminal UI sized pane 2 and has not left yet.
    sizer(&client, 2, true)?;
    server_grid(&client, 2, 2, (40, 10))?;
    frames(&mut rt, 3);
    rt.update(|desk, _| desk.toggle_zoom());
    frames(&mut rt, 4);
    rt.update(|desk, _| {
        desk.came_home();
        desk.toggle_zoom();
    });
    frames(&mut rt, 4);
    assert_eq!(
        sent_for(&client, 2),
        [(id(2), want.0, want.1)],
        "leaving it was a use of this window"
    );
    Ok(())
}

#[test]
fn a_server_is_known_to_name_sizers_by_naming_one() -> Outcome {
    // Storing metadata is not naming sizers: an older server does the
    // first and never the second, and gets no size without input.
    let (client, mut rt) = fixture_with_sizers();
    rt.poll = Some(Desk::poll);
    rt.frame(0.01);
    resizes(&client);
    at_rest(&client, &mut rt)?;
    let want = wanted(&rt, 1)?;
    server_grid(&client, 1, 3, (50, 12))?;
    frames(&mut rt, 20);
    assert!(resizes(&client).is_empty(), "it may be another's to size");
    // It names one, which then leaves: the size was lost.
    sizer(&client, 1, true)?;
    frames(&mut rt, 3);
    sizer(&client, 1, false)?;
    frames(&mut rt, 20);
    assert_eq!(resizes(&client), [(id(1), want.0, want.1)]);
    Ok(())
}
