use super::*;

fn runtime() -> rune::Runtime<State> {
    let target = phux_client_runtime::Target::uds("/tmp/not-used");
    crate::test_support::runtime(
        super::super::with_target(target, None),
        crate::ui::view,
        (393.0, 852.0),
        rune::Env::new(true, 2.0),
    )
}

#[test]
fn edge_colour_is_the_settings_page_or_the_terminal_ground_as_srgb() {
    crate::test_support::isolated_preferences(
        "mobile::host::tests::edge_colour_is_the_settings_page_or_the_terminal_ground_as_srgb",
        || {
            let mut rt = runtime();
            // No terminal yet: the theme's own ground, encoded for UIKit.
            let ground = edge_srgb(&rt);
            let linear = crate::ui::phone_edge_color(&rt.state);
            assert!(ground.iter().all(|c| (0.0..=1.0).contains(c)), "{ground:?}");
            let lifted = ground.iter().zip([linear.r, linear.g, linear.b]);
            assert!(
                lifted.into_iter().all(|(srgb, linear)| *srgb >= linear),
                "sRGB encoding never darkens a linear value"
            );
            rt.update(|state, _| state.settings_open = true);
            assert_ne!(edge_srgb(&rt), ground, "Settings paints its own page");
        },
    );
}

#[test]
fn a_pinch_over_the_galaxy_zooms_it_and_leaves_the_text_size() {
    let mut rt = runtime();
    rt.update(|state, _| state.toggle_galaxy());
    rt.frame(0.0);
    let size = rt.state.settings.font_size;
    let before = rt.state.galaxy.camera.scale;
    pinch(&mut rt, rune::TouchPhase::Started, 1.0, 196.0, 426.0);
    pinch(&mut rt, rune::TouchPhase::Moved, 1.5, 196.0, 426.0);
    pinch(&mut rt, rune::TouchPhase::Ended, 2.0, 196.0, 426.0);
    let after = rt.state.galaxy.camera.scale;
    assert!(after > before * 1.5, "zoomed in: {before} -> {after}");
    pinch(&mut rt, rune::TouchPhase::Started, 1.0, 196.0, 426.0);
    pinch(&mut rt, rune::TouchPhase::Ended, 0.5, 196.0, 426.0);
    assert!(rt.state.galaxy.camera.scale < after, "and back out");
    assert!((rt.state.settings.font_size - size).abs() < f32::EPSILON);
}

#[test]
fn a_tapped_card_opens_the_inbox_or_its_pane_and_nothing_else() {
    let mut rt = runtime();
    assert!(open_link(&mut rt, "phux://inbox"));
    assert!(open_link(&mut rt, "phux://inbox/"), "open already");
    assert!(rt.state.inbox.open);
    assert!(open_link(&mut rt, "phux://pane/@3"));
    assert!(!rt.state.inbox.open);
    for other in [
        "phux://connect?quic=quic://mini:8788",
        "phux://folder/tmp",
        "phux://session/work",
        "phux://pane/3",
    ] {
        assert!(!open_link(&mut rt, other), "{other}");
    }
}

#[test]
fn a_frames_requests_are_taken_once_and_copies_leave_as_plain_text() {
    crate::test_support::isolated_preferences(
        "mobile::host::tests::a_frames_requests_are_taken_once_and_copies_leave_as_plain_text",
        || {
            let mut rt = runtime();
            let quiet = json!({"connection": false, "paste": false, "attach": null,
        "attaching": null, "copied_text": null, "menu": null, "menu_request": null,
        "open_urls": [], "open_in_app": [], "haptics": [], "presence": null,
        "attached": false, "paste_menu": null, "covered": false});
            assert_eq!(take_requests(&mut rt), quiet);
            rt.update(|state, tx| {
                state.toggle_machines();
                tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Medium));
                tx.haptic(rune::Haptic::Selection);
                tx.copy("selected words".to_owned());
                let native = state.native.as_mut().unwrap();
                native.paste_requested = true;
                native.in_app_urls.push("http://localhost:5173/".to_owned());
            });
            assert_eq!(
                take_requests(&mut rt),
                json!({"connection": true, "paste": true, "attach": null,
            "attaching": null, "copied_text": "selected words", "menu": null, "menu_request": null,
            "open_urls": [], "open_in_app": ["http://localhost:5173/"],
            "haptics": ["medium", "selection"],
            "presence": null,
            "attached": false, "paste_menu": null, "covered": false})
            );
            assert_eq!(take_requests(&mut rt), quiet, "each request is served once");
        },
    );
}
