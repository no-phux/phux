//! Settings' overflow cues, through the real view and renderer instances.

use super::{Category, Desk, Runtime, rect, runtime};
use crate::test_support::drive::settle_frames;
use rune::a11y::Action;

fn fades(rt: &Runtime<Desk>, viewport: &str) -> Vec<[f32; 4]> {
    // Ancestor clipping (a sheet's border) trims the viewport inside its layout box.
    // Rune can also put the viewport's clip and mask on a spatial node shared by its draws.
    let [x, y, w, h] = crate::ui::element(rt, viewport).visible;
    let nodes = rt.spatial_nodes();
    rt.instances
        .iter()
        .map(|i| {
            nodes
                .get(usize::from(i.spatial_id()))
                .filter(|_| i.spatial_id() != 0)
                .map_or((i.clip, i.fade), |node| (node.clip, node.fade))
        })
        .filter(|(clip, _)| {
            (clip[0] - x).abs() < 0.5
                && (clip[1] - y).abs() < 0.5
                && (clip[2] - x - w).abs() < 0.5
                && (clip[3] - y - h).abs() < 0.5
        })
        .map(|(_, fade)| rune::render::unpack_fade(fade).0)
        .collect()
}

fn assert_edges(rt: &Runtime<Desk>, viewport: &str, top: f32, bottom: f32) {
    let masks = fades(rt, viewport);
    assert!(!masks.is_empty(), "{viewport} has drawn content");
    assert!(
        masks
            .iter()
            .any(|f| (f[1] - top).abs() < 0.5 && (f[3] - bottom).abs() < 0.5),
        "{viewport} expected top={top}, bottom={bottom}: {masks:?}"
    );
}

fn wheel(rt: &mut Runtime<Desk>, viewport: &str, delta: f32) {
    let [x, y, w, h] = rect(rt, viewport);
    rt.wheel(x + w / 2.0, y + h / 2.0, delta);
    settle_frames(rt, 2, 1.0);
}

#[test]
fn overflowing_settings_fade_only_the_hidden_edges_in_both_forms() {
    for (phone, size) in [(false, (520.0, 360.0)), (true, (393.0, 852.0))] {
        let mut rt = runtime(size, phone);
        rt.update(|d, tx| {
            tx.instant();
            // Real search results spanning multiple categories, not filler rows.
            d.settings_ui.query = rune::TextEdit::new("a");
        });
        settle_frames(&mut rt, 2, 1.0);
        let content = rt.state.settings_scroller();
        assert_edges(&rt, content, 0.0, -24.0);
        wheel(&mut rt, content, -60.0);
        assert_edges(&rt, content, 16.0, -24.0);
        wheel(&mut rt, content, -100_000.0);
        assert_edges(&rt, content, 16.0, 0.0);
        wheel(&mut rt, content, 100_000.0);
        assert_edges(&rt, content, 0.0, -24.0);
    }
}

#[test]
fn short_settings_and_phone_categories_have_no_fade() {
    for (phone, size) in [(false, (1100.0, 720.0)), (true, (393.0, 852.0))] {
        let mut rt = runtime(size, phone);
        rt.update(|d, tx| {
            tx.instant();
            d.settings_category(Category::Developer);
        });
        settle_frames(&mut rt, 2, 1.0);
        // A phone's level has its own scroller.
        let scroller = rt.state.settings_scroller();
        assert_edges(&rt, scroller, 0.0, 0.0);
        assert!(
            fades(&rt, scroller)
                .iter()
                .all(|f| f[1] == 0.0 && f[3] == 0.0)
        );
    }
}

#[test]
fn keyboard_reveal_keeps_settings_controls_clear_of_the_fades() {
    let targets = ["copy-diagnostics", "set-confirm-close", "settings-theme"];
    for (phone, size) in [(false, (520.0, 360.0)), (true, (320.0, 568.0))] {
        let mut rt = runtime(size, phone);
        rt.update(|d, tx| {
            tx.instant();
            d.settings_ui.query = rune::TextEdit::new("a");
        });
        settle_frames(&mut rt, 2, 1.0);
        assert!(rt.accessibility_action("settings-query", Action::Focus, None));
        let mut visited = std::collections::HashSet::new();
        // Every row matching "a" is a stop or more, every shortcut row too:
        // Tab on until each target has had focus.
        for _ in 0..400 {
            if targets.iter().all(|key| visited.contains(*key)) {
                break;
            }
            rt.key(crate::keys::plain(rune::Key::Tab));
            settle_frames(&mut rt, 2, 1.0);
            let focused = rt
                .elements()
                .into_iter()
                .find(|e| e.focused)
                .expect("Tab focus");
            let Some(key) = focused.key.filter(|key| targets.contains(&key.as_str())) else {
                continue;
            };
            visited.insert(key.clone());
            let [_, y, _, h] = rect(&rt, &key);
            let [_, top, _, height] = rect(&rt, rt.state.settings_scroller());
            assert!(
                y >= top && y + h <= top + height + 0.5,
                "{key} phone={phone} fully visible: y={y} h={h}, viewport={top}+{height}"
            );
            // At an end, the matching mask is hard. Else the control's
            // whole row, not just its text, stops outside the fade.
            for fade in fades(&rt, rt.state.settings_scroller()) {
                assert!(fade[1] == 0.0 || y >= top + 16.0 - 0.5, "{key} clear above");
                assert!(
                    fade[3] == 0.0 || y + h <= top + height - 24.0 + 0.5,
                    "{key} clear below"
                );
            }
        }
        assert!(
            targets.iter().all(|key| visited.contains(*key)),
            "phone={phone}: {visited:?}"
        );
    }
}

#[test]
fn minimum_desktop_category_rail_has_directional_overflow_cues() {
    let mut rt = runtime((520.0, 360.0), false);
    settle_frames(&mut rt, 2, 1.0);
    assert_edges(&rt, "settings-navigation", 0.0, -24.0);
    wheel(&mut rt, "settings-navigation", -40.0);
    assert_edges(&rt, "settings-navigation", 16.0, -24.0);
    wheel(&mut rt, "settings-navigation", -100_000.0);
    assert_edges(&rt, "settings-navigation", 16.0, 0.0);
}

/// Where the content stands: scrolled (a top fade) or not, and whether more
/// waits below.
fn edges(rt: &Runtime<Desk>) -> (bool, bool) {
    let masks = fades(rt, rt.state.settings_scroller());
    (
        masks.iter().any(|f| f[1] > 0.5),
        masks.iter().any(|f| f[3] < -0.5),
    )
}

#[test]
fn a_changed_search_starts_at_its_first_result_in_both_forms() {
    for (phone, size) in [(false, (520.0, 360.0)), (true, (393.0, 852.0))] {
        let mut rt = runtime(size, phone);
        assert!(rt.accessibility_action("settings-query", Action::Focus, None));
        rt.frame(0.0);
        rt.key(crate::keys::plain(rune::Key::Text("a".into())));
        settle_frames(&mut rt, 2, 1.0);
        let scroll_down = |rt: &mut Runtime<Desk>| {
            let content = rt.state.settings_scroller();
            wheel(rt, content, -60.0);
            assert!(edges(rt).0, "scrolled into the results");
        };
        scroll_down(&mut rt);
        // A caret move keeps the place.
        rt.key(crate::keys::plain(rune::Key::Left));
        rt.frame(0.0);
        assert!(edges(&rt).0, "a caret move keeps the offset");
        rt.key(crate::keys::plain(rune::Key::End));
        rt.key(crate::keys::plain(rune::Key::Text("t".into())));
        rt.frame(0.0);
        assert_eq!(rt.state.settings_ui.query.text, "at");
        assert_eq!(
            edges(&rt),
            (false, true),
            "typed: first result, first frame"
        );
        scroll_down(&mut rt);
        // Escape clears on a phone; on the desktop it closes Settings.
        if phone {
            rt.key(crate::keys::plain(rune::Key::Escape));
        } else {
            rt.update(Desk::clear_settings_search);
        }
        rt.frame(0.0);
        assert_eq!(rt.state.settings_ui.query.text, "");
        assert!(!edges(&rt).0, "cleared: back at the top, first frame");
    }
}
