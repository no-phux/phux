//! Animation picks from a menu like Density and Liquid Glass, rather than
//! stepping on each press with nothing to show it would.

use super::Category;
use crate::desk::Desk;
use crate::test_support::drive::settle_frames;
use rune::Runtime;

fn appearance() -> Runtime<Desk> {
    let desk = crate::test_support::settings_window();
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), env);
    rt.update(move |d, tx| {
        d.settings_category(Category::Appearance);
        tx.instant();
    });
    settle_frames(&mut rt, 3, 1.0);
    rt
}

/// The kit menu's rows over the Animation row, by title, with their keys.
fn menu(rt: &Runtime<Desk>) -> Vec<(String, String)> {
    (rt.elements().into_iter())
        .filter(|e| e.path.contains("settings-motion-menu") && e.role.starts_with("menuitem"))
        .filter_map(|e| Some((e.label?, e.key?)))
        .collect()
}

fn pick(rt: &mut Runtime<Desk>, title: &str) {
    rt.update(|d, _| d.settings_ui.choice_menu = Some("settings-motion"));
    settle_frames(rt, 3, 1.0);
    let rows = menu(rt);
    let titles: Vec<_> = rows.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(titles, ["Natural", "Snappy", "Off"]);
    let key = (rows.iter())
        .find(|(t, _)| t == title)
        .expect(title)
        .1
        .clone();
    let (x, y) = rt.find(&key).expect("drawn");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle_frames(rt, 3, 1.0);
}

#[test]
fn animation_is_a_picker_with_its_value_and_a_pop_up_mark() {
    let mut rt = appearance();
    let row = crate::ui::element(&rt, "settings-motion");
    assert!(
        (rt.elements().into_iter())
            .any(|e| e.key.as_deref() == Some("choice-mark") && e.path.starts_with(&row.path)),
        "the pop-up button's mark"
    );
    pick(&mut rt, "Off");
    assert_eq!(rt.state.motion_label(), "Off", "any value in one pick");
    assert_eq!(rt.state.settings_ui.choice_menu, None, "the pick closes it");
    pick(&mut rt, "Snappy");
    assert_eq!(rt.state.motion_label(), "Snappy");
    pick(&mut rt, "Snappy");
    assert_eq!(rt.state.motion_label(), "Snappy", "the current pick stays");
}
