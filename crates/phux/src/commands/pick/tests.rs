use super::*;

fn items(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn feed(list: &[&str], chunks: &[&[u8]]) -> Step {
    said(list, false, chunks).0
}

/// What it comes to, and what is drawn meanwhile.
fn said(list: &[&str], many: bool, chunks: &[&[u8]]) -> (Step, String) {
    let items = items(list);
    let mut picker = Picker {
        items: &items,
        many,
        line: Vec::new(),
    };
    let mut echo = Vec::new();
    for chunk in chunks {
        let step = picker.feed(chunk, &mut echo);
        if step != Step::More {
            return (step, String::from_utf8_lossy(&echo).into_owned());
        }
    }
    (Step::More, String::from_utf8_lossy(&echo).into_owned())
}

fn picked(list: &[&str]) -> Step {
    Step::Picked(items(list))
}

#[test]
fn several_are_picked_in_the_order_of_the_list() {
    let several = |typed: &str| said(&["a", "b c", "d"], true, &[typed.as_bytes()]);
    for typed in ["3 1\r", "3,1\r", "d, a\r", " 1 3 1 \r"] {
        assert_eq!(several(typed).0, picked(&["a", "d"]), "{typed}");
    }
    // An item with a blank in it is one item.
    assert_eq!(several("b c\r").0, picked(&["b c"]));
    // One word that names nothing picks nothing.
    let (step, drawn) = several("1 9\r");
    assert_eq!(step, Step::More);
    assert!(drawn.contains("no such choice"), "{drawn}");
    let (step, drawn) = several("\r");
    assert_eq!(step, Step::More);
    assert!(drawn.contains("nothing chosen"), "{drawn}");
    assert_eq!(several("1 3\x1b").0, Step::Cancel);
    // Without --multi there is one choice.
    assert_eq!(feed(&["a", "b"], &[b"1 2\r"]), Step::More);
}

#[test]
fn a_client_names_several_one_a_line() {
    let list = items(&["a", "b  c", "a", "2"]);
    let given = |text| choices(&list, true, text);
    assert_eq!(given("2\nb c"), Some(items(&["b  c", "2"])));
    assert_eq!(given("a\na"), Some(items(&["a", "a"])));
    assert_eq!(given("a\nzz"), None);
    assert_eq!(choices(&list, false, "a\n2"), None);
}

#[test]
fn a_typed_answer_picks_by_text_then_by_number() {
    // A client's card types the exact item and Enter, in one read.
    assert_eq!(feed(&["a", "b"], &[b"b\r"]), picked(&["b"]));
    assert_eq!(feed(&["a", "b"], &[b"2", b"\r"]), picked(&["b"]));
    // Exact text wins over a number, so a card's answer is never misread.
    assert_eq!(feed(&["2", "1"], &[b"1\r"]), picked(&["1"]));
    // A card types an item as it shows it, with one space for a run.
    assert_eq!(
        feed(&["main    2h ago"], &[b"main 2h ago\r"]),
        picked(&["main    2h ago"])
    );
    // Backspace drops a whole character before the choice is read.
    assert_eq!(
        feed(&["é", "ab"], &["éx".as_bytes(), b"\x7f\r"]),
        picked(&["é"])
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
    assert_eq!(feed(&["a"], &[b"zz\r", b"1\r"]), picked(&["a"]));
}

#[test]
fn only_a_question_with_every_item_is_named_a_pick() {
    let whole = question("Which?", &items(&["a|b", "c  d"]), false);
    assert_eq!(whole.suggestions, ["a|b", "c d"]);
    assert!(whole.id.starts_with("pick-"));
    let many: Vec<_> = (0..17).map(|n| n.to_string()).collect();
    let cut = question("Which?", &many, true);
    assert_eq!(cut.suggestions.len(), 16);
    assert!(cut.id.starts_with("list-"));
    assert!(cut.many && !whole.many);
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
