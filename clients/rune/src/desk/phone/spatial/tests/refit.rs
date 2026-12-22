use super::*;
use phux_client_runtime::Client;
use phux_protocol::wire::frame::FrameKind;

pub(super) fn resizes(client: &Client) -> Vec<(ResourceId, u16, u16)> {
    outbound(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::ResizeTerminal {
                terminal_id,
                cols,
                rows,
                ..
            } => Some((terminal_id, cols, rows)),
            _ => None,
        })
        .collect()
}

fn area(desk: &mut Desk, clock: f64, height: f32) {
    desk.clock = clock;
    desk.laid_out(id(1), [0.0, 0.0, 360.0, height]);
}

#[test]
fn a_phone_resize_burst_sends_only_the_settled_grid() {
    let (client, mut rt) = fixture(true);
    let desk = &mut rt.state;
    for (clock, height) in [(2.0, 500.0), (2.04, 420.0), (2.08, 320.0)] {
        area(desk, clock, height);
        assert!(
            resizes(&client).is_empty(),
            "an intermediate grid reached the PTY"
        );
    }
    // Repeated layouts at the same grid do not postpone its deadline.
    area(desk, 2.18, 320.0);
    assert!(resizes(&client).is_empty());
    desk.clock = 2.201;
    desk.fit();
    let (cols, rows) = desk.metrics().fit([360.0, 320.0]);
    assert_eq!(resizes(&client), [(id(1), cols, rows)]);
    desk.clock = 10.0;
    desk.fit();
    assert!(
        resizes(&client).is_empty(),
        "one settled proposal, not a timer loop"
    );
}

#[test]
fn a_phone_round_trip_back_to_its_grid_never_resizes_the_pty() {
    let (client, mut rt) = fixture(true);
    let desk = &mut rt.state;
    let [w, h] = desk.connection.areas[&id(1)];
    let fitted = desk.connection.fitted[&id(1)];
    area(desk, 2.0, 500.0);
    desk.clock = 2.05;
    desk.laid_out(id(1), [0.0, 0.0, w, h]);
    desk.clock = 3.0;
    desk.fit();
    assert_eq!(desk.connection.fitted[&id(1)], fitted);
    assert!(resizes(&client).is_empty());
}

#[test]
fn desktop_resizes_and_a_phones_first_grid_do_not_wait() {
    let (client, mut rt) = fixture(false);
    area(&mut rt.state, 2.0, 500.0);
    assert!(!resizes(&client).is_empty());
    let (client, mut rt) = fixture(true);
    rt.state.connection.fitted.clear();
    area(&mut rt.state, 2.0, 500.0);
    assert_eq!(
        resizes(&client).len(),
        1,
        "an opening terminal fits immediately"
    );
}

#[test]
fn navigating_during_a_pending_fit_never_resizes_the_old_pane() {
    let (client, mut rt) = fixture(true);
    area(&mut rt.state, 2.0, 500.0);
    assert!(resizes(&client).is_empty());
    rt.state.focus_pane(&id(2));
    rt.state.clock = 3.0;
    rt.state.laid_out(id(2), [0.0, 0.0, 360.0, 320.0]);
    let sizes = resizes(&client);
    assert_eq!(sizes.len(), 1);
    assert_eq!(sizes[0].0, id(2));
}

#[test]
fn phone_layout_arms_a_deadline_and_poll_fits_without_another_layout_or_input() {
    let (client, mut rt) = fixture(true);
    rt.poll = Some(Desk::poll);
    rt.frame(0.01);
    resizes(&client);
    rt.set_viewport((393.0, 700.0), 2.0);
    // The nested spatial stage measures, rebuilds its pane, then delivers
    // that pane's queued layout after poll. The following poll arms its wake.
    for _ in 0..4 {
        rt.frame(0.01);
        assert!(resizes(&client).is_empty());
    }
    let deadline = rt
        .wake_deadline()
        .expect("an idle terminal must wake for its fit");
    assert!(deadline > rt.state.clock && deadline <= rt.state.clock + 0.12);
    rt.frame(deadline - rt.state.clock - 0.005);
    assert!(resizes(&client).is_empty());
    rt.frame(0.01);
    let sizes = resizes(&client);
    assert_eq!(sizes.len(), 1);
    let expected = rt.state.metrics().fit(rt.state.connection.areas[&id(1)]);
    assert_eq!(sizes[0], (id(1), expected.0, expected.1));
    rt.frame(1.0);
    assert!(resizes(&client).is_empty());
}

#[test]
fn moving_a_phone_pane_without_changing_its_grid_does_not_restart_the_wait() {
    let (client, mut rt) = fixture(true);
    let desk = &mut rt.state;
    area(desk, 2.0, 320.0);
    desk.clock = 2.1;
    desk.laid_out(id(1), [20.0, 40.0, 360.1, 320.1]);
    assert!(resizes(&client).is_empty());
    desk.clock = 2.121;
    desk.fit();
    assert_eq!(resizes(&client).len(), 1);
    assert_eq!(
        desk.connection.origins[&id(1)],
        [20.0, 40.0],
        "hit testing moves immediately"
    );
}

#[test]
fn a_native_viewport_change_cannot_release_the_expired_previous_measurement() {
    let (client, mut rt) = fixture(true);
    area(&mut rt.state, 2.0, 500.0);
    assert!(resizes(&client).is_empty());
    // As in the bridge: UIKit changed bounds, but Rune's queued on_layout
    // has not arrived. Even an already-due proposal must not go out now.
    crate::mobile::viewport_changed(&mut rt);
    rt.set_viewport((393.0, 700.0), 2.0);
    rt.state.clock = 2.2;
    rt.state.fit();
    assert!(resizes(&client).is_empty());
    assert!(
        rt.state.connection.areas.contains_key(&id(1)),
        "a sub-threshold change may deliver no layout"
    );
    area(&mut rt.state, 2.21, 320.0);
    assert!(resizes(&client).is_empty());
    rt.state.clock = 2.331;
    rt.state.fit();
    let (cols, rows) = rt.state.metrics().fit([360.0, 320.0]);
    assert_eq!(resizes(&client), [(id(1), cols, rows)]);
}

#[test]
fn native_sub_threshold_and_scale_only_changes_keep_a_usable_measurement() {
    let (client, mut rt) = fixture(true);
    rt.poll = Some(Desk::poll);
    rt.frame(0.01);
    resizes(&client);
    let initial = rt.state.connection.areas[&id(1)];
    // Rune suppresses on_layout for a sub-half-point rect change. This is
    // also the native layer's pixel-rounded, effectively unchanged case.
    crate::mobile::viewport_changed(&mut rt);
    rt.set_viewport((393.01, 852.0), 2.0);
    for _ in 0..20 {
        rt.frame(0.01);
    }
    assert_eq!(rt.state.connection.areas[&id(1)], initial);
    assert!(resizes(&client).is_empty());

    // A device-pixel scale change need not move a pane in points either,
    // but its cell pixels must still reach the PTY after settling.
    let before = rt.state.connection.fitted[&id(1)];
    crate::mobile::viewport_changed(&mut rt);
    rt.set_viewport((393.01, 852.0), 3.0);
    for _ in 0..20 {
        rt.frame(0.01);
    }
    assert!(rt.state.connection.areas.contains_key(&id(1)));
    assert_ne!(rt.state.connection.fitted[&id(1)].1, before.1);
    assert!(!resizes(&client).is_empty());

    // A later pinch/font change still has an area to fit, even without
    // another viewport layout. Never leave the terminal permanently stuck.
    rt.update(|d, _| d.zoom(Some(d.settings.font_size + 2.0)));
    assert!(!resizes(&client).is_empty());
}

#[test]
fn using_the_desktop_takes_back_a_pane_another_client_resized() {
    let (client, mut rt) = fixture(false);
    // The polls a new layout takes to be measured (`frame::converge`).
    poll(&mut rt);
    poll(&mut rt);
    let desk = &mut rt.state;
    let (cols, rows) = desk.connection.fitted[&id(1)].0;
    // The fixture's server grid stays 80x24: some other client's size.
    assert_ne!((cols, rows), (80, 24));
    resizes(&client);
    desk.fit();
    assert!(
        resizes(&client).is_empty(),
        "its own size is still on its way: nothing is sent twice"
    );
    desk.reclaim_fits();
    assert!(resizes(&client).contains(&(id(1), cols, rows)));
}

fn poll_now(rt: &mut rune::Runtime<Desk>, dt: f64) {
    rt.update(|d, tx| {
        let clock = d.clock + dt;
        d.poll(clock, tx);
    });
}

#[test]
fn an_opened_split_takes_the_stage_size_in_the_poll_that_shows_it() {
    let (client, mut rt) = fixture(true);
    rt.poll = Some(Desk::poll);
    rt.frame(0.01);
    resizes(&client);
    let stage = rt.state.phone.as_ref().expect("a phone").stage;
    rt.state.focus_pane(&id(2));
    poll_now(&mut rt, 0.01);
    let area = stage.map(|side| side - 2.0 * crate::ui::PHONE_PAD);
    let (cols, rows) = rt.state.metrics().fit(area);
    assert_eq!(
        resizes(&client),
        [(id(2), cols, rows)],
        "sent before the pane's first layout or the spring to the stage"
    );
    // The spring carrying the split to the stage lays it out on the way:
    // none of those sizes reaches the PTY.
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    assert!(resizes(&client).is_empty());
    assert_eq!(rt.state.connection.fitted[&id(2)].0, (cols, rows));
}

#[test]
fn reopening_a_pane_another_client_resized_proposes_its_size_again() {
    let (client, mut rt) = fixture(true);
    rt.poll = Some(Desk::poll);
    rt.frame(0.01);
    // The fixture's server grid stays 80x24: some other client's size.
    let size = rt.state.connection.fitted[&id(1)].0;
    assert_ne!(size, (80, 24));
    rt.state.focus_pane(&id(2));
    settle_springs(&mut rt);
    resizes(&client);
    rt.state.focus_pane(&id(1));
    rt.frame(0.01);
    assert_eq!(
        resizes(&client),
        [(id(1), size.0, size.1)],
        "a remembered fit the live grid no longer shows is sent again"
    );
}

#[test]
fn an_opened_pane_hides_the_old_grid_until_its_size_arrives_or_a_moment_passes() {
    let (client, mut rt) = fixture(true);
    rt.poll = Some(Desk::poll);
    rt.frame(0.01);
    rt.state.focus_pane(&id(2));
    rt.frame(0.01);
    let asked = rt.state.connection.fitted[&id(2)].0;
    resizes(&client);
    assert!(rt.state.phone_holds_grid(&id(2), (80, 24)), "the old grid");
    assert!(
        !rt.state.phone_holds_grid(&id(2), asked),
        "the grid it asked for"
    );
    assert!(!rt.state.phone_holds_grid(&id(1), (80, 24)));
    let deadline = rt.wake_deadline().expect("a wake to let the hold go");
    assert!(deadline <= rt.state.clock + 0.4 + 1e-6);
    // The server here never answers: past the hold the old grid shows,
    // fading in onto the ground it was held on.
    rt.frame(0.41);
    assert!(!rt.state.phone_holds_grid(&id(2), (80, 24)));
    assert!(rt.state.phone_brightens(&id(2)), "fading in");
    rt.frame(0.21);
    assert!(!rt.state.phone_brightens(&id(2)));
    assert!(resizes(&client).is_empty(), "and nothing is sent again");
}

/// The palette takes the key bar's place, so the stage behind it grows. A
/// full-screen program must not be redrawn for that, there and back.
#[test]
fn a_sheet_over_the_terminal_never_resizes_the_pty() {
    let (client, mut rt) = fixture(true);
    let desk = &mut rt.state;
    let [w, h] = desk.connection.areas[&id(1)];
    desk.palette_open = true;
    desk.clock = 2.0;
    desk.laid_out(id(1), [0.0, 0.0, w, h + 60.0]);
    desk.clock = 4.0;
    desk.fit();
    assert!(resizes(&client).is_empty(), "grown under the palette");
    desk.palette_open = false;
    desk.laid_out(id(1), [0.0, 0.0, w, h]);
    desk.clock = 6.0;
    desk.fit();
    assert!(resizes(&client).is_empty(), "back where it was");

    // A size that did change under it (a rotation) goes out once it closes.
    desk.palette_open = true;
    desk.laid_out(id(1), [0.0, 0.0, w, 320.0]);
    desk.palette_open = false;
    desk.fit();
    desk.clock = 8.0;
    desk.fit();
    assert_eq!(resizes(&client).len(), 1);
}

/// A pane opened from the screen the phone already holds, while the server
/// is still sending its first screen again (a resync, a reconnect): its
/// size goes out on the tap, not after that whole screen has arrived, so
/// the screen does not re-lay out seconds later (`phux-4hqmt.5`).
#[test]
fn a_pane_shown_mid_bootstrap_sends_its_size_at_once() -> Result<(), Box<dyn std::error::Error>> {
    let (client, mut rt) = fixture(true);
    rt.poll = Some(Desk::poll);
    rt.frame(0.01);
    resizes(&client);
    // The server starts id(2)'s first screen again; it has not finished.
    let [begin, chunk, _ready] = crate::wire_fixture::bootstrap_frames(
        &id(2),
        [2, 2],
        phux_protocol::caps::BootstrapStreamProfile::SynthesizedVtRaw,
        [80, 24],
        b"Pane 2 again\r\n",
    );
    client.feed(begin).map_err(|e| e.to_string())?;
    client.feed(chunk).map_err(|e| e.to_string())?;
    rt.state.focus_pane(&id(2));
    rt.frame(0.01);
    let stage = rt.state.phone.as_ref().ok_or("a phone")?.stage;
    let area = stage.map(|side| side - 2.0 * crate::ui::PHONE_PAD);
    let (cols, rows) = rt.state.metrics().fit(area);
    assert_eq!(resizes(&client), [(id(2), cols, rows)]);
    Ok(())
}
