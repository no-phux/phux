use super::super::goal::Tone;
use super::super::read::{Page, Part};
use super::{Item, Table, Written};

fn table(text: &str) -> (Page, Table) {
    let page = Page::own(text, None);
    let tables = page.parts.iter().filter_map(|part| match part {
        Part::Table(table) => Some(table.clone()),
        Part::Text(_) | Part::Quiet(_) => None,
    });
    let [table] = tables.collect::<Vec<_>>().try_into().unwrap();
    (page, table)
}

fn lines(item: &Item) -> [&str; 2] {
    [&item.title.source, &item.line.source]
}

/// The words that have a colour.
fn coloured(written: &Written) -> Vec<&str> {
    let tones = written.tones.iter();
    tones.map(|(at, _)| &written.source[at.clone()]).collect()
}

const BOARD: &str = "\
|   | task | state | who | since |  |  |
|---|---|---|---|--:|---|---|
| 1 | Fix *it* | [open](phux:as/quiet) |  |  |  | [Start](phux:do/start) [Take](phux:do/take) |
| 2 | Test it | [running](phux:as/busy) | Kim | 2m |  | [Done](phux:do/done) |
| 3 |  | [done](phux:as/good) |  | 14:02 |  |  |
";

#[test]
fn a_row_is_a_title_a_line_and_its_buttons() {
    let (page, board) = table(BOARD);
    let [open, running, done] = &board.items[..] else {
        panic!("{board:?}")
    };
    assert_eq!(open.title.source, "1 Fix *it*");
    assert_eq!(coloured(&open.title), ["1"], "its number is quiet");
    assert_eq!(open.buttons, [0, 1]);
    assert_eq!(open.spoken, "1 Fix it, state open");
    assert_eq!(running.title.source, "2 Test it");
    assert!(running.line.source.ends_with(" · Kim · 2m"));
    assert_eq!(page.buttons[running.buttons[0]].label, "Done");
    assert_eq!(done.title.source, "3");
    assert!(done.line.source.ends_with(" · since 14:02"));
    let words = [open, running, done].map(|item| coloured(&item.line));
    assert_eq!(words, [["open"], ["running"], ["done"]]);
}

#[test]
fn a_sign_before_a_title_keeps_its_own_colour() {
    let (_, table) = table("| | task |\n|---|---|\n| [!](phux:as/bad) | Build |\n");
    let title = &table.items[0].title;
    assert_eq!(coloured(title).last(), Some(&"!"));
    assert_eq!(title.tones.last().unwrap().1, Tone::Bad);
}

#[test]
fn a_column_that_says_nothing_takes_no_room() {
    let (_, board) = table(BOARD);
    let heads: Vec<_> = board.columns.iter().map(|one| one.head.trim()).collect();
    assert_eq!(heads, ["", "task", "state", "who", "since", ""]);
    assert_eq!(coloured(&board.whole), ["open", "running", "done"]);
    assert_eq!(board.whole.source.lines().count(), 5);
}

#[test]
fn a_cell_that_begins_a_line_stays_words() {
    let (_, table) =
        table("| a | b |\n|---|---|\n| # x | 1. `p\\|q` [y](phux:as/bad) |\n| 1. z | - |\n");
    let [first, second] = &table.items[..] else {
        panic!("{table:?}")
    };
    assert_eq!(first.title.source, "&#35; x");
    assert!(first.line.source.starts_with("1&#46; `p|q` [y]"));
    assert_eq!(coloured(&first.line), ["y"]);
    assert_eq!(lines(second), ["1&#46; z", "b -"]);
}

/// A button before it is gone from the list's words, and its space too.
#[test]
fn words_behind_a_button_stay_words() {
    let (_, table) = table(
        "| a |\n|---|\n| [Go](phux:do/go) # [x](phux:as/bad) |\n| [Go](phux:do/go) [x]: note |\n",
    );
    let titles = table.items.iter().map(|item| &item.title);
    let titles: Vec<_> = titles.collect();
    assert!(titles[0].source.starts_with("&#35; [x]"));
    assert_eq!(coloured(titles[0]), ["x"]);
    assert!(
        titles[1].source.starts_with("&#91;x]"),
        "{}",
        titles[1].source
    );
}

/// Each part is drawn for itself, and what a link means may stand in another.
#[test]
fn a_reference_leads_somewhere_from_every_part() {
    let page = Page::of_others("[a][x]\n\n| [b][x] |\n|---|\n| ![c][x] |\n\n[x]: https://a.b\n");
    let [Part::Text(text), Part::Table(table), ..] = &page.parts[..] else {
        panic!("{page:?}")
    };
    assert!(text.source.starts_with("[a](<https\\:"), "{}", text.source);
    assert!(table.whole.source.starts_with("| [b](<https\\:"));
    assert!(table.items[0].title.source.starts_with("![c](<https\\:"));
}
