//! A desktop window's pane sizes converge on what the server holds
//! (`desk::frame::converge`), with no key pressed.

use phux_client_runtime::Client;
use phux_protocol::wire::frame::{FrameKind, RESOURCE_SIZED_BY_KEY, Scope};
use rune::Runtime;
use std::sync::Arc;

use super::refit::resizes;
use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;

/// A desktop window on the fixture's three-pane group, on a server that
/// says who sized each pane, polling, with its
/// first sizes sent and never answered: every grid is the server's 80x24.
pub(super) fn desktop() -> (Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture_with_sizers();
    rt.poll = Some(Desk::poll);
    // A server that names sizers names this window after its first size.
    rt.state.sizers_named();
    rt.frame(0.01);
    resizes(&client);
    (client, rt)
}

/// The server's grid of pane `n` becomes `size`, as after a resize by any
/// client; `generation` tells its screens apart.
pub(super) fn server_grid(client: &Client, n: u32, generation: u64, size: (u16, u16)) -> Outcome {
    let frames = crate::wire_fixture::bootstrap_frames(
        &id(n),
        [u64::from(n), generation],
        phux_protocol::caps::BootstrapStreamProfile::SynthesizedVtRaw,
        size.into(),
        b"resized\r\n",
    );
    for frame in frames {
        client.feed(frame).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The server names another client as pane `n`'s sizer, or withdraws the
/// record as it does when that client's connection closes.
pub(super) fn sizer(client: &Client, n: u32, other: bool) -> Outcome {
    let value = other.then(|| br#"{"client":9,"platform":"ios"}"#.to_vec());
    client
        .feed(FrameKind::MetadataChanged {
            scope: Scope::Resource(id(n)),
            key: RESOURCE_SIZED_BY_KEY.to_owned(),
            value,
            actor: None,
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn frames(rt: &mut Runtime<Desk>, count: usize) {
    for _ in 0..count {
        rt.frame(0.05);
    }
}

pub(super) fn wanted(rt: &Runtime<Desk>, n: u32) -> Result<(u16, u16), &'static str> {
    rt.state.last_fit(&id(n)).ok_or("the pane was never fitted")
}

/// Another client sizes pane 1 to `small` on screen `generation`.
pub(super) fn another_client_resizes(
    client: &Client,
    rt: &mut Runtime<Desk>,
    generation: u64,
    small: (u16, u16),
) -> Outcome {
    sizer(client, 1, true)?;
    server_grid(client, 1, generation, small)?;
    frames(rt, 3);
    Ok(())
}

#[test]
fn a_pane_another_client_resized_and_left_is_sized_again_with_no_input() -> Outcome {
    let (client, mut rt) = desktop();
    let want = wanted(&rt, 1)?;
    server_grid(&client, 1, 2, want)?;
    frames(&mut rt, 3);
    assert!(resizes(&client).is_empty(), "at its own size: at rest");

    // Twice over, at the same sizes: toggling a nested terminal UI.
    for round in 0..2 {
        another_client_resizes(&client, &mut rt, 3 + 2 * round, (40, 10))?;
        assert!(
            resizes(&client).is_empty(),
            "the size follows whoever is driving"
        );
        // Its connection closes: the server withdraws the record and
        // keeps the size.
        sizer(&client, 1, false)?;
        rt.frame(0.05);
        assert_eq!(
            resizes(&client),
            [(id(1), want.0, want.1)],
            "round {round}: the window takes its size back by itself"
        );
        frames(&mut rt, 20);
        assert!(
            resizes(&client).is_empty(),
            "sent once while it is on its way"
        );
        server_grid(&client, 1, 4 + 2 * round, want)?;
        frames(&mut rt, 3);
        assert!(resizes(&client).is_empty(), "and at rest once it lands");
    }
    Ok(())
}

#[test]
fn a_pane_a_live_client_sizes_is_left_alone_until_the_window_is_used() -> Outcome {
    let (client, mut rt) = desktop();
    let want = wanted(&rt, 1)?;
    for n in 1..=3 {
        server_grid(&client, n, 2, wanted(&rt, n)?)?;
    }
    another_client_resizes(&client, &mut rt, 3, (40, 10))?;
    frames(&mut rt, 20);
    assert!(resizes(&client).is_empty(), "two live clients do not fight");
    rt.update(|desk, _| desk.reclaim_fits());
    assert_eq!(
        resizes(&client),
        [(id(1), want.0, want.1)],
        "using the window takes the size back"
    );
    Ok(())
}

#[test]
fn a_resize_on_its_way_is_never_sent_twice() -> Outcome {
    let (client, mut rt) = desktop();
    // The fixture's server never answered the first sizes: every pane's
    // grid still differs from the size sent, with no sizer recorded.
    let want = wanted(&rt, 1)?;
    assert_ne!(want, (80, 24));
    frames(&mut rt, 40);
    assert!(resizes(&client).is_empty(), "no resend loop");
    // A grid of a third size, with nobody sizing it, is another's leftover.
    server_grid(&client, 1, 2, (50, 12))?;
    frames(&mut rt, 40);
    assert_eq!(
        resizes(&client),
        [(id(1), want.0, want.1)],
        "sent once more"
    );
    Ok(())
}

#[test]
fn a_lost_size_waits_for_the_resize_throttle() -> Outcome {
    let (client, mut rt) = desktop();
    rt.update(|desk, _| {
        desk.resize_live();
        desk.laid_out(id(1), [0.0, 0.0, 300.0, 200.0]);
    });
    assert_eq!(resizes(&client).len(), 1, "the resize under way sent one");
    server_grid(&client, 1, 2, (50, 12))?;
    rt.update(|desk, _| desk.fit_now());
    assert!(resizes(&client).is_empty(), "held: one was just sent");
    frames(&mut rt, 10);
    assert_eq!(
        resizes(&client).len(),
        1,
        "and sent once the throttle allows"
    );
    Ok(())
}

#[test]
fn a_pane_that_left_the_screen_keeps_no_fit_state() -> Outcome {
    let (client, mut rt) = desktop();
    let state = |rt: &Runtime<Desk>, n: u32| {
        let c = &rt.state.connection;
        [
            c.fitted.contains_key(&id(n)),
            c.areas.contains_key(&id(n)),
            c.origins.contains_key(&id(n)),
        ]
    };
    assert_eq!(state(&rt, 2), [true; 3]);
    // Zooming pane 1 destroys the other panes' views.
    rt.update(|desk, _| desk.toggle_zoom());
    frames(&mut rt, 3);
    assert!(rt.state.view_of(&id(2)).is_none());
    assert_eq!(state(&rt, 2), [false; 3], "nothing outlives the view");
    assert_eq!(state(&rt, 1), [true; 3]);
    resizes(&client);

    // Back on screen it is measured again, and sized from that rect.
    rt.update(|desk, _| desk.toggle_zoom());
    frames(&mut rt, 3);
    assert_eq!(state(&rt, 2), [true; 3]);
    let area = rt.state.pane_area(&id(2)).ok_or("measured again")?;
    let (cols, rows) = rt.state.metrics().fit(area);
    assert_eq!(sent_for(&client, 2), [(id(2), cols, rows)]);
    Ok(())
}

/// A poll `dt` after the last, then the frame it asked for. The fixture's
/// frames run ahead of the desk's clock, which only a poll moves.
pub(super) fn step(rt: &mut Runtime<Desk>, dt: f64) {
    rt.update(|desk, tx| {
        let clock = desk.clock + dt;
        desk.poll(clock, tx);
    });
    rt.frame(0.01);
}

pub(super) fn sent_for(client: &Client, n: u32) -> Vec<(ResourceId, u16, u16)> {
    (resizes(client).into_iter())
        .filter(|(pane, ..)| *pane == id(n))
        .collect()
}

#[test]
fn the_pane_standing_in_for_an_arrangement_on_its_way_is_not_sized() -> Outcome {
    let (client, mut rt) = fixture_awaiting_arrangement();
    for _ in 0..3 {
        step(&mut rt, 0.01);
    }
    assert_eq!(rt.state.connection.layout, Some(LayoutNode::Leaf(id(1))));
    let stage = rt
        .state
        .pane_area(&id(1))
        .ok_or("the stand-in is laid out")?;
    assert_eq!(
        rt.state.last_fit(&id(1)),
        None,
        "the whole stage is not this pane's size"
    );
    assert!(resizes(&client).is_empty());

    install(&client, &doc(), 1);
    rt.poll = Some(Desk::poll);
    frames(&mut rt, 4);
    let tile = rt.state.pane_area(&id(1)).ok_or("its tile")?;
    assert!(tile[0] < stage[0], "a tile of the arrangement");
    let (cols, rows) = rt.state.metrics().fit(tile);
    assert_eq!(
        sent_for(&client, 1),
        [(id(1), cols, rows)],
        "sized once, at its tile"
    );
    Ok(())
}

#[test]
fn an_arrangement_that_never_comes_does_not_leave_the_pane_unsized() -> Outcome {
    use crate::desk::frame::awaited::ARRANGEMENT_WAIT;
    let (client, mut rt) = fixture_awaiting_arrangement();
    step(&mut rt, 0.01);
    assert!(resizes(&client).is_empty());
    rt.update(|desk, tx| desk.wake_fits(tx));
    assert!(rt.wake_deadline().is_some(), "a wake for the wait's end");
    step(&mut rt, ARRANGEMENT_WAIT);
    let stage = rt
        .state
        .pane_area(&id(1))
        .ok_or("the stand-in is laid out")?;
    let (cols, rows) = rt.state.metrics().fit(stage);
    assert_eq!(resizes(&client), [(id(1), cols, rows)]);
    step(&mut rt, 1.0);
    assert!(resizes(&client).is_empty(), "once");
    Ok(())
}
