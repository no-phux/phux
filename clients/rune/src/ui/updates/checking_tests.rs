//! Check now answers in place: its button stays where it is, held and
//! saying it checks, a spinner beside it only once that is slow; the line
//! above keeps its last answer, nothing below moves, and the corner card
//! stays shut.

use rune::{Env, Runtime};

use crate::desk::updates::Work;
use crate::desk::{Desk, SettingsCategory};
use crate::ui::delay::SHOW_AFTER;

fn about() -> Runtime<Desk> {
    let mut rt = crate::test_support::runtime(
        crate::test_support::settings_window(),
        crate::ui::view,
        (1100.0, 900.0),
        Env::new(false, 1.0),
    );
    rt.frame(0.0);
    rt.update(|d, tx| {
        tx.instant();
        d.updater.install = Ok("/Applications/Phux Rune.app".into());
        d.settings_category(SettingsCategory::About);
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
fn a_check_from_settings_holds_its_place_and_answers_there() {
    let mut rt = about();
    let below = top(&rt, "set-update-auto");
    assert!(crate::ui::shows(&rt, "Not checked yet"));
    // What the button's press starts, without reaching the network.
    rt.update(|d, _| d.updater.work = Work::Checking);
    play(&mut rt, SHOW_AFTER - 0.05);
    let check = crate::ui::element(&rt, "update-check");
    assert_eq!(check.label.as_deref(), Some("Checking…"));
    assert!(!check.focusable, "held while it checks");
    assert!(
        crate::ui::shows(&rt, "Not checked yet"),
        "the last answer stays"
    );
    assert!(
        (top(&rt, "set-update-auto") - below).abs() < 0.5,
        "nothing moves"
    );
    assert_eq!(seen(&rt, "update-checking"), Some(0.0), "quiet at first");
    play(&mut rt, 0.5);
    assert!(seen(&rt, "update-checking").is_some_and(|o| o > 0.9));
    assert!(rt.find("update-card").is_none(), "the corner stays shut");
    rt.update(|d, _| d.updater.work = Work::Idle);
    play(&mut rt, 0.5);
    assert_eq!(
        crate::ui::element(&rt, "update-check").label.as_deref(),
        Some("Check now")
    );
    assert!((top(&rt, "set-update-auto") - below).abs() < 0.5);
}

#[test]
fn only_a_check_asked_for_elsewhere_opens_the_corner_card() {
    let mut desk = crate::test_support::window();
    // A copy that can't update answers at once, with no worker.
    desk.updater.install = Err("Development build: updates are off.");
    desk.updater.check_in_place();
    assert!(!desk.updater.card_open(), "Settings answers in place");
    desk.updater.check_now();
    assert!(
        desk.updater.card_open(),
        "the palette's check answers in the corner"
    );
}
