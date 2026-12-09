//! What the sheet shows stays while it is read again: a refresh keeps the
//! files and the sheet's size, a pick keeps the last diff until the next
//! one lands, and the first read already stands at the sheet's full size.
//! Each says it is waiting only once that takes long enough to notice.

use super::*;
use crate::ui::delay::SHOW_AFTER;

fn sheet_h(rt: &Runtime<Desk>) -> f32 {
    crate::ui::element(rt, "changes").rect[3]
}

/// How visible the element keyed `key` is: `None` when it isn't there.
fn seen(rt: &Runtime<Desk>, key: &str) -> Option<f32> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.opacity)
}

fn play(rt: &mut Runtime<Desk>, seconds: f64) {
    crate::test_support::play(rt, seconds);
}

/// The sheet open on two files, the first one's diff shown.
fn listed(client: &Client, rt: &mut Runtime<Desk>) {
    use CheckoutArea::Unstaged;
    open(rt);
    let id = request(client, &CheckoutRequest::Status);
    reply(
        client,
        id,
        status(vec![entry("a", Unstaged), entry("b", Unstaged)]),
    );
    poll(rt);
    let id = diff_request(client, "a", Unstaged);
    reply(client, id, diff("a", Unstaged));
    poll(rt);
    play(rt, 1.0);
}

#[test]
fn the_first_read_stands_at_the_size_its_answer_has() {
    use CheckoutArea::Unstaged;
    let (client, mut rt) = fixture(true);
    open(&mut rt);
    play(&mut rt, 1.0);
    let reading = sheet_h(&rt);
    assert!(rt.find("changes-columns").is_some(), "its columns, empty");
    let id = request(&client, &CheckoutRequest::Status);
    reply(&client, id, status(vec![entry("a", Unstaged)]));
    poll(&mut rt);
    let id = diff_request(&client, "a", Unstaged);
    reply(&client, id, diff("a", Unstaged));
    poll(&mut rt);
    play(&mut rt, 1.0);
    let read = sheet_h(&rt);
    assert!(
        (read - reading).abs() <= 1.0,
        "the sheet holds its size: {reading} while reading, {read} once read"
    );
}

#[test]
fn a_refresh_keeps_the_files_and_says_so_only_once_it_is_slow() {
    let (client, mut rt) = fixture(true);
    listed(&client, &mut rt);
    let before = sheet_h(&rt);
    press(&mut rt, Key::Text("r".into()));
    let id = request(&client, &CheckoutRequest::Status);
    play(&mut rt, SHOW_AFTER - 0.05);
    assert!(rt.find("changes-row-1").is_some(), "the files stay");
    assert!(rt.find("changes-diff").is_some(), "the diff stays");
    assert!(!crate::ui::shows(&rt, "Reading"), "no loading words");
    assert_eq!(seen(&rt, "changes-refreshing"), Some(0.0), "quiet at first");
    assert!((sheet_h(&rt) - before).abs() <= 0.5, "the sheet keeps its size");
    play(&mut rt, 0.5);
    assert!(
        seen(&rt, "changes-refreshing").is_some_and(|o| o > 0.9),
        "a slow refresh says so in its button's place"
    );
    reply(
        &client,
        id,
        status(vec![
            entry("a", CheckoutArea::Unstaged),
            entry("b", CheckoutArea::Unstaged),
        ]),
    );
    poll(&mut rt);
    play(&mut rt, 1.0);
    assert!(!rt.state.connection.changes.refreshing());
    assert_eq!(seen(&rt, "changes-refreshing"), None);
    assert!((sheet_h(&rt) - before).abs() <= 0.5);
}

#[test]
fn a_pick_keeps_the_last_diff_until_the_next_lands() {
    use CheckoutArea::Unstaged;
    let (client, mut rt) = fixture(true);
    listed(&client, &mut rt);
    press(&mut rt, Key::Down);
    let id = diff_request(&client, "b", Unstaged);
    assert!(rt.state.connection.changes.diff_stale());
    play(&mut rt, SHOW_AFTER - 0.05);
    assert!(!crate::ui::shows(&rt, "Reading file diff"));
    assert!(rt.find(crate::desk::DIFF_SELECTION).is_some(), "the last diff");
    assert_eq!(seen(&rt, "changes-diff-stale"), Some(0.0));
    play(&mut rt, 0.5);
    assert!(seen(&rt, "changes-diff-stale").is_some_and(|o| o > 0.9));
    reply(&client, id, diff("b", Unstaged));
    poll(&mut rt);
    play(&mut rt, 0.5);
    assert!(!rt.state.connection.changes.diff_stale());
    assert_eq!(seen(&rt, "changes-diff-stale"), None);
}
