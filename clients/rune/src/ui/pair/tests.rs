//! A code being made keeps the place the code has: the last code stays,
//! veiled under a spinner once that takes long enough to notice, and with
//! none its plate stands at full size. The devices under it never move.

use rune::{Env, Runtime};

use super::GEOMETRY;
use crate::desk::{Desk, SettingsCategory};
use crate::ui::delay::SHOW_AFTER;

fn window() -> Runtime<Desk> {
    let mut rt = crate::test_support::runtime(
        crate::test_support::settings_window(),
        crate::ui::view,
        (1100.0, 900.0),
        Env::new(false, 1.0),
    );
    rt.frame(0.0);
    rt.update(|d, tx| {
        tx.instant();
        d.connection.resources.images = Some(rune::ImageCache::new(std::sync::Arc::new(|| {})));
        d.settings_category(SettingsCategory::RemoteHosts);
        d.pairing_fixture();
    });
    play(&mut rt, 1.0);
    rt
}

fn play(rt: &mut Runtime<Desk>, seconds: f64) {
    crate::test_support::play(rt, seconds);
}

fn top(rt: &Runtime<Desk>, key: &str) -> f32 {
    crate::ui::element(rt, key).rect[1]
}

fn seen(rt: &Runtime<Desk>, key: &str) -> Option<f32> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.opacity)
}

#[test]
fn a_new_code_keeps_the_last_in_place_until_it_lands() {
    let mut rt = window();
    let devices = top(&rt, "pair-devices");
    // As New code does: the old code stays up while the next is made.
    rt.update(|d, _| d.settings_ui.pairing.minting = true);
    play(&mut rt, SHOW_AFTER - 0.05);
    assert!(rt.find("pair-qr").is_some(), "the last code stays");
    assert!(
        (top(&rt, "pair-devices") - devices).abs() < 0.5,
        "nothing moves"
    );
    assert_eq!(seen(&rt, "pair-qr-spinner"), Some(0.0), "quiet at first");
    play(&mut rt, 0.5);
    assert!(seen(&rt, "pair-qr-spinner").is_some_and(|o| o > 0.9));
    assert!(seen(&rt, "pair-qr-veil").is_some_and(|o| o > 0.9));
    rt.update(|d, _| d.settings_ui.pairing.minting = false);
    play(&mut rt, 0.5);
    assert_eq!(seen(&rt, "pair-qr-spinner"), None);
    assert!((top(&rt, "pair-devices") - devices).abs() < 0.5);
}

#[test]
fn a_first_code_stands_on_its_plate_at_full_size() {
    let mut rt = window();
    let devices = top(&rt, "pair-devices");
    rt.update(|d, _| {
        d.settings_ui.pairing.code = None;
        d.settings_ui.pairing.qr = None;
        d.settings_ui.pairing.minting = true;
    });
    play(&mut rt, SHOW_AFTER - 0.05);
    let plate = crate::ui::element(&rt, "pair-minting").rect;
    assert!((plate[3] - GEOMETRY.qr).abs() < 0.5, "the code's own size");
    assert!(
        !crate::ui::shows(&rt, "Making") || quiet(&rt),
        "quiet at first"
    );
    assert!(
        (top(&rt, "pair-devices") - devices).abs() < 0.5,
        "nothing moves"
    );
    play(&mut rt, 0.5);
    assert!(crate::ui::shows(&rt, "Making a code…"));
}

/// The caption is on screen but not yet seen.
fn quiet(rt: &Runtime<Desk>) -> bool {
    rt.elements()
        .into_iter()
        .filter(|e| e.text.as_deref().is_some_and(|t| t.contains("Making")))
        .all(|e| e.opacity == 0.0)
}
