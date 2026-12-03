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
    rt.update(|d, _| {
        d.connection
            .find_query
            .replace_text("no such words anywhere");
        d.run_search();
    });
    settle(&mut rt);
    let tree = rt.accessibility_json();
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
