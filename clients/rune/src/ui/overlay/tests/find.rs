//! Find's complete toolbar at its smallest width and its named controls.
use super::*;
use crate::ui::overlay::{EXTENTS, find_panel};

#[test]
fn find_keeps_a_usable_editor_and_close_button_in_a_narrow_split() {
    let mut desk = window(true, None, true).state;
    desk.open_find();
    desk.connection.find_query.replace_text("no such words");
    let mut rt = crate::test_support::runtime(
        desk,
        |desk, cx| {
            let t = crate::ui::Tokens::for_window(desk, cx);
            let terminal = &desk.connection.shown.as_ref().unwrap().resource;
            rune::el()
                .w_full()
                .h_full()
                .child(find_panel(desk, terminal, EXTENTS.find_min_w, &t).unwrap())
        },
        (188.0, 300.0),
        Env::new(true, SCALE),
    );
    settle(&mut rt);
    let query = crate::ui::element(&rt, "find-query").visible;
    let close = crate::ui::element(&rt, "find-close").visible;
    assert!(query[2] >= phux_design::tokens::SPACE.s16);
    assert!(close[2] >= phux_design::tokens::SPACE.pointer_min);
    assert!(query[1] + query[3] <= close[1], "{query:?} {close:?}");
    let case = crate::ui::element(&rt, "find-case");
    assert!(case.rect[2] >= phux_design::tokens::SPACE.pointer_min);
    assert!(case.rect[3] >= phux_design::tokens::SPACE.pointer_min);
    for child in rt
        .elements()
        .into_iter()
        .filter(|e| e.path == case.path || e.path.starts_with(&format!("{}/", case.path)))
    {
        assert!(
            child.visible[2] >= child.rect[2] - 0.5 && child.visible[3] >= child.rect[3] - 0.5,
            "the whole case control fits: {child:?}"
        );
    }
    let before = case.rect;
    rt.update(|d, _| d.toggle_find_case());
    settle(&mut rt);
    assert_eq!(crate::ui::element(&rt, "find-case").rect, before);
    assert_eq!(crate::ui::element(&rt, "find-query").visible, query);
}

/// Named controls and a query that matches nothing marking its field invalid.
#[test]
fn the_find_bar_names_its_controls_and_marks_a_miss_invalid() {
    let mut rt = window(true, None, false);
    rt.update(|d, _| d.open_find());
    settle(&mut rt);
    let case = crate::ui::element(&rt, "find-case");
    assert_eq!(case.role, "checkbox");
    assert_eq!(case.label.as_deref(), Some("Match case"));
    for (key, name) in [
        ("find-older", "Older match"),
        ("find-newer", "Newer match"),
        ("find-close", "Close find"),
    ] {
        let button = crate::ui::element(&rt, key);
        assert_eq!(button.role, "button", "{key}");
        assert_eq!(button.label.as_deref(), Some(name), "{key}");
    }
    let tree = rt.accessibility_json();
    assert!(!has(find_by(&tree, "key", "find-query"), "invalid"));
    assert!(crate::ui::keyed(&tree, "find-status").is_none());
    rt.update(|d, _| {
        d.connection
            .find_query
            .replace_text("no such words anywhere");
        d.run_search();
    });
    settle(&mut rt);
    let tree = rt.accessibility_json();
    assert!(has(find_by(&tree, "key", "find-status"), "live-polite"));
    assert_eq!(
        find_by(&tree, "key", "find-query")["description"],
        "no matches"
    );
    assert!(
        has(find_by(&tree, "key", "find-query"), "invalid"),
        "a miss is invalid"
    );
    let case_on = rt.state.connection.find.as_ref().unwrap().case_sensitive;
    let (x, y) = rt.find("find-case").expect("the case checkbox");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_ne!(
        rt.state.connection.find.as_ref().unwrap().case_sensitive,
        case_on,
        "Aa toggles case"
    );
}

#[test]
fn find_describes_matches_until_the_query_is_cleared() {
    let mut rt = window(true, None, false);
    rt.update(|d, _| d.open_find());
    for query in ["Welcome", ""] {
        rt.update(|d, _| {
            d.connection.find_query.replace_text(query);
            d.run_search();
        });
        settle(&mut rt);
        let tree = rt.accessibility_json();
        let field = find_by(&tree, "key", "find-query");
        if query.is_empty() {
            assert!(crate::ui::keyed(&tree, "find-status").is_none());
            assert!(field["description"].is_null());
        } else {
            assert_eq!(field["description"], "1 of 1");
            assert!(has(find_by(&tree, "key", "find-status"), "live-polite"));
        }
    }
}

/// A long query widens the bar leftward from the pane's trailing edge,
/// its field with it, up to two fifths of the pane; past that the field
/// scrolls.
#[test]
fn the_find_bar_grows_with_its_query_then_scrolls() {
    let mut rt = window(true, None, false);
    rt.update(|d, _| d.open_find());
    settle(&mut rt);
    let rect = |rt: &Runtime<Desk>, key: &str| crate::ui::element(rt, key).rect;
    let right = |r: [f32; 4]| r[0] + r[2];
    let type_in = |rt: &mut Runtime<Desk>, query: String| {
        rt.update(move |d, _| {
            d.connection.find_query.replace_text(&query);
            d.run_search();
        });
        settle(rt);
    };
    let usual = rect(&rt, "find-bar");
    let id = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    let [pane_w, _] = rt.state.pane_area(&id).unwrap();
    type_in(&mut rt, "cargo".to_owned());
    assert_eq!(rect(&rt, "find-bar"), usual, "a short query keeps it");
    let field = rect(&rt, "find-field");
    type_in(&mut rt, "expected function, found".to_owned());
    let grown = rect(&rt, "find-bar");
    let wider = rect(&rt, "find-field");
    assert!(grown[2] > usual[2] + 1.0, "{usual:?} -> {grown:?}");
    assert!(grown[2] < pane_w * 0.4 - 1.0, "not yet at its reach");
    assert!(
        (right(grown) - right(usual)).abs() < 0.5,
        "it grows leftward"
    );
    assert!(
        wider[2] - field[2] >= grown[2] - usual[2] - 0.5,
        "the field takes the growth: {field:?} -> {wider:?}"
    );
    type_in(&mut rt, "a long query that keeps on going ".repeat(8));
    let widest = rect(&rt, "find-bar");
    assert!(widest[2] <= pane_w * 0.4 + 0.5, "{pane_w}: {widest:?}");
    assert!((right(widest) - right(usual)).abs() < 0.5);
}
