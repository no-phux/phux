//! What the sheet shows stays while it is read again: a refresh keeps the
//! files and the sheet's size, a pick keeps the last diff until the next
//! one lands, and the first read already stands at the sheet's full size.
//! Each says it is waiting only once that takes long enough to notice.
//! The diff on screen keeps its own file's name over it, and the next
//! file's starts at its top.

use std::fmt::Write as _;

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
    assert!(
        (sheet_h(&rt) - before).abs() <= 0.5,
        "the sheet keeps its size"
    );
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
    assert!(
        rt.find(crate::desk::DIFF_SELECTION).is_some(),
        "the last diff"
    );
    assert_eq!(seen(&rt, "changes-diff-stale"), Some(0.0));
    play(&mut rt, 0.5);
    assert!(seen(&rt, "changes-diff-stale").is_some_and(|o| o > 0.9));
    reply(&client, id, diff("b", Unstaged));
    poll(&mut rt);
    play(&mut rt, 0.5);
    assert!(!rt.state.connection.changes.diff_stale());
    assert_eq!(seen(&rt, "changes-diff-stale"), None);
}

/// A long diff of `path`: more lines than the pane shows.
fn long_diff(path: &str) -> CheckoutAnswer {
    let lines: String = (0..80).fold(String::new(), |mut out, i| {
        let _ = writeln!(out, "+{path}-line-{i:02}");
        out
    });
    CheckoutAnswer::Diff(CheckoutDiff {
        path: path.to_owned(),
        area: CheckoutArea::Unstaged,
        text: format!("@@ -0,0 +1,80 @@\n{lines}"),
        truncated: false,
        binary: false,
    })
}

/// The name over the diff on screen.
fn diff_title(rt: &Runtime<Desk>) -> String {
    let title = crate::ui::element(rt, "changes-diff-title");
    title.text.unwrap_or_default()
}

/// How far the diff pane is read down: zero at its top.
fn read_down(rt: &Runtime<Desk>) -> f32 {
    let pane = crate::ui::element(rt, crate::desk::DIFF_PANE).rect[1];
    pane - crate::ui::element(rt, "changes-diff-title").rect[1]
}

/// Answer the status read out with files `a` and `b`, then the diff of
/// `file` it asks for with a long one.
fn answer(client: &Client, rt: &mut Runtime<Desk>, file: &str) {
    use CheckoutArea::Unstaged;
    let id = request(client, &CheckoutRequest::Status);
    reply(
        client,
        id,
        status(vec![entry("a", Unstaged), entry("b", Unstaged)]),
    );
    poll(rt);
    let id = diff_request(client, file, Unstaged);
    reply(client, id, long_diff(file));
    poll(rt);
    play(rt, 0.5);
}

fn read_to(rt: &mut Runtime<Desk>, y: f32) {
    rt.update(|_, tx| tx.scroll_to_instant(crate::desk::DIFF_PANE, 0.0, y));
    rt.frame(0.0);
}

#[test]
fn a_pick_keeps_the_last_files_name_over_its_lines_and_starts_the_next_at_its_top() {
    let (client, mut rt) = fixture(true);
    open(&mut rt);
    answer(&client, &mut rt, "a");
    let top = read_down(&rt);
    read_to(&mut rt, 100_000.0);
    assert!(read_down(&rt) - top > 100.0, "a is read well down");
    press(&mut rt, Key::Down);
    let id = diff_request(&client, "b", CheckoutArea::Unstaged);
    play(&mut rt, SHOW_AFTER - 0.05);
    assert_eq!(rt.state.connection.changes.picked, 1, "b is picked at once");
    assert_eq!(diff_title(&rt), "a", "a's lines stay under a's name");
    reply(&client, id, long_diff("b"));
    poll(&mut rt);
    play(&mut rt, 0.5);
    assert_eq!(diff_title(&rt), "b");
    let down = read_down(&rt);
    assert!((down - top).abs() < 0.5, "b starts at its top: {down}");
    // A refresh of the same file keeps where it is read to.
    read_to(&mut rt, 200.0);
    let kept = read_down(&rt);
    assert!(kept - top > 100.0);
    press(&mut rt, Key::Text("r".into()));
    answer(&client, &mut rt, "b");
    let down = read_down(&rt);
    assert!(
        (down - kept).abs() < 0.5,
        "a refresh keeps its place: {down}"
    );
}
