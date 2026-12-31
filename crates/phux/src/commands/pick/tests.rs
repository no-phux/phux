use super::*;

fn items(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn feed(list: &[&str], chunks: &[&[u8]]) -> Step {
    let items = items(list);
    let mut picker = Picker {
        items: &items,
        line: Vec::new(),
    };
    let mut echo = Vec::new();
    for chunk in chunks {
        let step = picker.feed(chunk, &mut echo);
        if step != Step::More {
            return step;
        }
    }
    Step::More
}

#[test]
fn a_typed_answer_picks_by_text_then_by_number() {
    // A client's card types the exact item and Enter, in one read.
    assert_eq!(feed(&["a", "b"], &[b"b\r"]), Step::Picked("b".into()));
    assert_eq!(feed(&["a", "b"], &[b"2", b"\r"]), Step::Picked("b".into()));
    // Exact text wins over a number, so a card's answer is never misread.
    assert_eq!(feed(&["2", "1"], &[b"1\r"]), Step::Picked("1".into()));
    // A card types an item as it shows it, with one space for a run.
    assert_eq!(
        feed(&["main    2h ago"], &[b"main 2h ago\r"]),
        Step::Picked("main    2h ago".into())
    );
    // Backspace drops a whole character before the choice is read.
    assert_eq!(
        feed(&["é", "ab"], &["éx".as_bytes(), b"\x7f\r"]),
        Step::Picked("é".into())
    );
}

#[test]
fn escape_and_ctrl_keys_cancel_but_an_arrow_does_not() {
    assert_eq!(feed(&["a"], &[b"\x1b"]), Step::Cancel);
    assert_eq!(feed(&["a"], &[b"\x03"]), Step::Cancel);
    assert_eq!(feed(&["a"], &[b"\x04"]), Step::Cancel);
    assert_eq!(feed(&["a"], &[b"\x1b[A"]), Step::More);
    // An unknown answer asks again rather than ending.
    assert_eq!(feed(&["a"], &[b"zz\r"]), Step::More);
    assert_eq!(feed(&["a"], &[b"zz\r", b"1\r"]), Step::Picked("a".into()));
}

#[test]
fn only_a_question_with_every_item_is_named_a_pick() {
    let whole = question("Which?", &items(&["a|b", "c  d"]));
    assert_eq!(whole.suggestions, ["a|b", "c d"]);
    assert!(whole.id.starts_with("pick-"));
    let many: Vec<_> = (0..17).map(|n| n.to_string()).collect();
    let cut = question("Which?", &many);
    assert_eq!(cut.suggestions.len(), 16);
    assert!(cut.id.starts_with("list-"));
}

#[test]
fn items_come_from_arguments_else_nonblank_stdin_lines() {
    let args = items(&["x"]);
    assert_eq!(items_from(args, &b"a\n"[..]).unwrap(), ["x"]);
    assert_eq!(
        items_from(Vec::new(), &b"a\n\n b\n"[..]).unwrap(),
        ["a", " b"]
    );
}
