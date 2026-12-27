//! Recovery changes runtime metadata, not the held terminal's presentation.

use super::*;
use crate::test_support::{drive, live};

fn poll_frame(rt: &mut rune::Runtime<Desk>) {
    let clock = rt.state.clock + drive::TICK;
    rt.update(move |desk, tx| {
        desk.poll(clock, tx);
    });
    rt.frame(drive::TICK);
}

fn header(rt: &rune::Runtime<Desk>) -> Vec<(String, [f32; 4], f32, f32, bool)> {
    rt.elements()
        .into_iter()
        .filter(|e| e.path.contains("/titlebar-lane/") || e.path.contains("/phone-place/"))
        .filter_map(|e| {
            e.text
                .filter(|s| !s.is_empty())
                .map(|text| (text, e.rect, e.opacity, e.scale, e.exiting))
        })
        .collect()
}

/// The held terminal's place, scale and whether it is leaving: what a
/// recovery must never touch. Its opacity only dims while it can't update
/// (`opacity`), and comes back.
fn held_frame(rt: &rune::Runtime<Desk>) -> Vec<([f32; 4], f32, bool)> {
    held_elements(rt)
        .map(|e| (e.rect, e.scale, e.exiting))
        .collect()
}

fn held_elements(rt: &rune::Runtime<Desk>) -> impl Iterator<Item = rune::ElementInfo> {
    rt.elements().into_iter().filter(|e| {
        e.key
            .as_deref()
            .is_some_and(|key| key == "pane-@1" || key == "pane-host-@1" || key == "grid-@1")
    })
}

/// The held terminal's grid's opacity as presented.
fn opacity(rt: &rune::Runtime<Desk>) -> f32 {
    held_elements(rt)
        .find(|e| e.key.as_deref() == Some("grid-@1"))
        .map_or(0.0, |e| e.opacity)
}

fn assert_header_separated(rt: &rune::Runtime<Desk>) {
    let fields = header(rt);
    for (index, first) in fields.iter().enumerate() {
        for second in fields.iter().skip(index + 1) {
            let (a, b) = (first.1, second.1);
            assert!(
                a[0] + a[2] <= b[0]
                    || b[0] + b[2] <= a[0]
                    || a[1] + a[3] <= b[1]
                    || b[1] + b[3] <= a[1],
                "header labels overlap: {first:?}, {second:?}"
            );
        }
    }
}

#[test]
fn runtime_selection_loss_and_recovery_never_reanimate_the_held_terminal() {
    for (phone, size) in [
        (false, (1100.0, 720.0)),
        (true, (393.0, 852.0)),
        (true, (320.0, 568.0)),
    ] {
        for reduced in [false, true] {
            for dark in [false, true] {
                steady_recovery(phone, size, reduced, dark);
            }
        }
    }
}

fn steady_recovery(phone: bool, size: (f32, f32), reduced: bool, dark: bool) {
    let client = Arc::new(Runtime::embedded(ControlOptions {
        session_recovery: SessionRecovery::CallerValidated,
        ..ControlOptions::default()
    }));
    let mut desk = crate::test_support::window().with_phone(phone);
    desk.link.heard = true;
    desk.connection.client = Some(Arc::clone(&client));
    let mut rt = live::live(desk, size, rune::Env::new(dark, 2.0));
    rt.set_system_reduced_motion(reduced);
    client.with_control(ControlPlane::connection_opened);
    greet(&client);
    poll_frame(&mut rt);
    stream(&client, 1, "held");
    poll_frame(&mut rt);
    drive::settle_layout(&mut rt);
    let held = held_frame(&rt);
    let title = header(&rt);
    let page = rt.state.page_key();
    assert_eq!(held.len(), 3, "one live pane, host and grid");
    assert!(!title.is_empty(), "actual window header");
    assert_eq!(client.selected_session(), Some(1));

    client.with_control(|control| control.connection_lost(None));
    poll_frame(&mut rt);
    rt.update(|d, _| d.link.down_for(std::time::Duration::from_secs(2)));
    poll_frame(&mut rt);
    assert!(rt.find("reconnect-banner").is_some());
    drive::settle_animations(&mut rt);

    // The runtime really drops selection on opening the next transport.
    // A status-only fixture cannot reproduce this remount.
    client.with_control(ControlPlane::connection_opened);
    assert_eq!(client.selected_session(), None);
    for _ in 0..3 {
        poll_frame(&mut rt);
        // The page is the terminal drawn, not the session selected: losing
        // the selection does not remount it.
        assert_eq!(rt.state.page_key(), page, "the page outlives the selection");
        assert_eq!(
            held_frame(&rt),
            held,
            "held picture during missing metadata"
        );
        assert_header_separated(&rt);
    }

    // Dimmed once, as the controls that need the server are: never twice.
    let dimmed = opacity(&rt);
    let offline = crate::ui::tokens::OFFLINE_OPACITY;
    assert!(
        (dimmed - offline).abs() < 1e-3,
        "stale looks stale: {dimmed}"
    );

    greet(&client);
    // The same incarnation re-attached the session: its stream answers.
    stream(&client, 2, "held");
    poll_frame(&mut rt);
    assert_eq!(rt.state.connection.status, Status::Attached);
    assert_eq!(client.selected_session(), Some(1));
    let (mut seen, mut banner) = (dimmed, 1.0_f32);
    for _ in 0..60 {
        assert_eq!(held_frame(&rt), held, "no recovery scale or exiting copy");
        assert_eq!(header(&rt), title, "no overlapping outgoing header");
        assert_header_separated(&rt);
        let now = opacity(&rt);
        assert!(now >= seen - 1e-4, "it only brightens: {seen} then {now}");
        seen = now;
        // Ready, the banner fades out where it is, never coming back.
        let going = rt.presented("reconnect-feedback").map_or(0.0, |(_, o)| o);
        assert!(going <= banner + 1e-4, "{banner} then {going}");
        banner = going;
        poll_frame(&mut rt);
    }
    assert!((seen - 1.0).abs() < 1e-3, "back at full: {seen}");
    assert!(rt.presented("reconnect-feedback").is_none(), "then gone");
}
