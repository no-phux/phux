//! A phone's pane sizes converge on what the server holds
//! (`desk::frame::converge`): the phone in use takes a lost size back, and
//! one that is only looking on never does.

use phux_client_runtime::Client;
use phux_protocol::wire::frame::{FrameKind, RESOURCE_SIZED_BY_KEY, Scope};
use rune::Runtime;
use std::sync::Arc;

use super::fixture::fixture_with_sizers;
use super::refit::resizes;
use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;
type Window = (Arc<Client>, Runtime<Desk>);

/// A phone just touched, showing pane 1, which the server holds at the
/// size the phone sent; and that size.
fn at_rest((client, mut rt): Window) -> Result<(Window, (u16, u16)), Box<dyn std::error::Error>> {
    rt.poll = Some(Desk::poll);
    rt.frame(0.01);
    let fitted = rt.state.connection.fitted.get(&id(1));
    let want = fitted.ok_or("the pane was never fitted")?.0;
    assert_ne!(want, (80, 24));
    resizes(&client);
    rt.update(|desk, _| desk.note_use());
    frames(&mut rt, 40);
    assert!(resizes(&client).is_empty(), "on its way: no resend loop");
    server_grid(&client, 2, want)?;
    frames(&mut rt, 3);
    assert!(resizes(&client).is_empty(), "at its own size: at rest");
    Ok(((client, rt), want))
}

/// The server's grid of pane 1 becomes `size`, as after a resize by any
/// client; `generation` tells its screens apart.
fn server_grid(client: &Client, generation: u64, size: (u16, u16)) -> Outcome {
    let frames = crate::wire_fixture::bootstrap_frames(
        &id(1),
        [1, generation],
        phux_protocol::caps::BootstrapStreamProfile::SynthesizedVtRaw,
        size.into(),
        b"resized\r\n",
    );
    for frame in frames {
        client.feed(frame).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The server names another client as pane 1's sizer, or withdraws the
/// record as it does when that client's connection closes.
fn sizer(client: &Client, other: bool) -> Outcome {
    let value = other.then(|| br#"{"client":9,"platform":"macos"}"#.to_vec());
    client
        .feed(FrameKind::MetadataChanged {
            scope: Scope::Resource(id(1)),
            key: RESOURCE_SIZED_BY_KEY.to_owned(),
            value,
            actor: None,
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn frames(rt: &mut Runtime<Desk>, count: usize) {
    for _ in 0..count {
        rt.frame(0.05);
    }
}

/// Another client sizes pane 1 to 40 by 10 on screen `generation`.
fn another_client_resizes(client: &Client, rt: &mut Runtime<Desk>, generation: u64) -> Outcome {
    sizer(client, true)?;
    server_grid(client, generation, (40, 10))?;
    frames(rt, 3);
    Ok(())
}

#[test]
fn a_pane_another_client_resized_and_left_is_sized_again_with_no_input() -> Outcome {
    let ((client, mut rt), want) = at_rest(fixture_with_sizers())?;
    for round in 0..2 {
        another_client_resizes(&client, &mut rt, 3 + 2 * round)?;
        assert!(
            resizes(&client).is_empty(),
            "the size follows whoever is driving"
        );
        // Its connection closes: the server withdraws the record and
        // keeps the size.
        sizer(&client, false)?;
        frames(&mut rt, 20);
        assert_eq!(
            resizes(&client),
            [(id(1), want.0, want.1)],
            "round {round}: the phone takes its size back by itself, once"
        );
        server_grid(&client, 4 + 2 * round, want)?;
        frames(&mut rt, 3);
        assert!(resizes(&client).is_empty(), "and at rest once it lands");
    }
    Ok(())
}

#[test]
fn a_pane_a_live_client_sizes_is_left_alone_until_the_phone_is_used() -> Outcome {
    let ((client, mut rt), want) = at_rest(fixture_with_sizers())?;
    another_client_resizes(&client, &mut rt, 3)?;
    frames(&mut rt, 20);
    assert!(resizes(&client).is_empty(), "two live clients do not fight");
    rt.update(|desk, _| desk.reclaim_fits());
    frames(&mut rt, 20);
    assert_eq!(
        resizes(&client),
        [(id(1), want.0, want.1)],
        "using the phone takes the size back"
    );
    Ok(())
}

#[test]
fn a_phone_not_in_use_leaves_a_lost_size_until_it_is_used() -> Outcome {
    let ((client, mut rt), want) = at_rest(fixture_with_sizers())?;
    another_client_resizes(&client, &mut rt, 3)?;
    rt.update(|desk, _| desk.focused = false);
    sizer(&client, false)?;
    frames(&mut rt, 20);
    assert!(
        resizes(&client).is_empty(),
        "an idle phone does not take the size"
    );
    rt.update(|desk, _| desk.focused = true);
    frames(&mut rt, 20);
    assert_eq!(resizes(&client), [(id(1), want.0, want.1)]);
    Ok(())
}

#[test]
fn a_server_is_known_to_name_sizers_by_naming_one() -> Outcome {
    // Without the records a lost size and a driven one look alike: two
    // windows in use would send theirs in turn for ever. Storing metadata
    // is not naming sizers: an older server does the first and never the
    // second.
    for sizers in [false, true] {
        let window = if sizers {
            fixture_with_sizers()
        } else {
            fixture(true)
        };
        let ((client, mut rt), want) = at_rest(window)?;
        server_grid(&client, 3, (50, 12))?;
        frames(&mut rt, 20);
        assert!(resizes(&client).is_empty(), "it may be another's to size");
        rt.update(|desk, _| desk.reclaim_fits());
        frames(&mut rt, 20);
        assert_eq!(resizes(&client), [(id(1), want.0, want.1)]);
    }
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
