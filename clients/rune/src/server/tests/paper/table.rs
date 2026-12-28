//! A table on a phone: whole where it has the room, else as a list.

use rune::rune_json::Value;

use super::super::Phone;
use crate::ui::element;

/// As `phux mission board` writes it.
const TASKS: &str = "\
# Ship the phone update\n\n\
**1** of 4 done, 1 asks you\n\n\
|   | task | state | who | since |   |   |\n\
|---|------|-------|-----|-------|---|---|\n\
| 1 | Fix the login test on the small machines | [open](phux:as/quiet) |  |  |  | [Start](phux:do/start?task=1) [Take](phux:do/take?task=1) |\n\
| 2 | Write what is new | [working](phux:as/busy) | [@9](phux://pane/@9) | 2m | Reads the last twenty changes |  |\n\
| 3 | Sign the build | [asks you](phux:as/warn) | [@12](phux://pane/@12) | now | Which key is it to be? | [Done](phux:do/done?task=3) |\n\
| 4 | Take new pictures | [done](phux:as/good) | [Pat Hall](phux:who/owner) | 1h | all 27 are right | [Reopen](phux:do/reopen?task=4) |\n";
const BUTTONS: [&str; 4] = [
    "phone-two-do-1:phux:do/start?task=1",
    "phone-two-do-1:phux:do/take?task=1",
    "phone-two-do-1:phux:do/done?task=3",
    "phone-two-do-1:phux:do/reopen?task=4",
];

fn small() -> String {
    let rows = "| Sign | [Go](phux:do/go) |\n| Send |  |\n";
    format!("| Task |  |\n|---|---|\n{rows}")
}

#[test]
fn a_wide_table_is_a_list_with_its_buttons_in_reach() {
    let mut phone = Phone::reading(|scene| scene.board, TASKS);
    phone.picture("paper-tasks");
    let words = phone.words();
    assert!(words.contains("1 Fix the login test"), "{words}");
    assert!(words.contains("working · @9 · 2m · Reads"), "{words}");
    phone.tap(BUTTONS[1]);
    let [(_, method, args)] = phone.pressed().try_into().unwrap();
    assert_eq!((&method[..], &args[..]), ("take", r#"{"task":"1"}"#));
}

#[test]
fn no_button_is_cut_at_the_largest_text() {
    let mut phone = Phone::reading(|scene| scene.board, TASKS);
    phone.does(|desk| {
        desk.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
    });
    phone.turn();
    phone.picture("paper-tasks-largest");
    let [x, _, width, height] = element(&phone.rt, BUTTONS[0]).rect;
    assert!(x >= 0.0 && x + width <= 393.0, "{x} {width}");
    assert!(width >= 44.0 && height >= 44.0);
}

#[test]
fn a_table_that_fits_has_its_words_beside_the_buttons() {
    let mut phone = Phone::reading(|scene| scene.board, &small());
    phone.picture("paper-small-table");
    assert!(phone.rt.find("row-0").is_none(), "it is no list");
    let texts = phone.rt.elements().into_iter();
    let mut texts = texts.filter(|one| one.text.as_ref().is_some_and(|text| text.contains("Sign")));
    let [_, top, _, height] = texts.next().unwrap().rect;
    let words = top + height / 2.0;
    let (_, button) = phone.rt.find("phone-two-do-1:phux:do/go").unwrap();
    assert!((words - button).abs() < 3.0, "{words} {button}");
}

#[test]
fn buttons_of_a_table_that_fits_stand_side_by_side() {
    let table = "| | task | state | |\n|---|---|---|---|\n| 1 | Fix | [open](phux:as/quiet) | [Start](phux:do/start) [Take](phux:do/take) |\n";
    let mut phone = Phone::reading(|scene| scene.board, table);
    phone.picture("paper-two-buttons");
    let top = |link: &str| element(&phone.rt, &format!("phone-two-do-1:phux:do/{link}")).rect[1];
    assert!((top("start") - top("take")).abs() < 1.0);
    let texts = phone.rt.elements().into_iter();
    let cells = texts.filter(|one| one.text.as_ref().is_some_and(|text| text.contains("<phux")));
    let heights: Vec<_> = cells.map(|one| one.rect[3]).collect();
    assert_eq!(heights, [44.0; 4], "each is one line");
}

#[test]
fn a_row_is_read_aloud_as_one_thing_with_its_actions() {
    let phone = Phone::reading(|scene| scene.board, TASKS);
    let tree = phone.rt.accessibility_json();
    let row = named(&tree, "3 Sign the build").unwrap();
    assert_eq!(row["role"].as_str(), Some("list-item"));
    let name = "3 Sign the build, state asks you, who @12, since now, Which key is it to be?";
    assert_eq!(row["name"].as_str(), Some(name));
    assert_eq!(row["key"].as_str(), Some("phone-two-item-1-2"));
    let actions = row["customActions"].as_array().unwrap().iter();
    let actions: Vec<_> = actions.map(|one| one["description"].as_str()).collect();
    assert_eq!(actions, [Some("Done"), Some("@12")]);
    assert!(row["children"].as_array().is_none_or(<[_]>::is_empty));
}

fn named<'a>(node: &'a Value, begins: &str) -> Option<&'a Value> {
    let name = node["name"].as_str().unwrap_or_default();
    if name.starts_with(begins) {
        return Some(node);
    }
    let mut children = node["children"].as_array().into_iter().flatten();
    children.find_map(|child| named(child, begins))
}
