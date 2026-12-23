//! Settings navigation's hierarchy, selected/hover/keyboard states, search
//! framing and grouped phone surfaces, through the real view and tokens.

use super::*;
use crate::test_support::drive::{rect, settle_frames};
use crate::ui::tokens::Paint;
use rune::{Cx, El, Env, Runtime};

fn surface(desk: &Desk, cx: &mut Cx<Desk>) -> El {
    if desk.phone.is_none() {
        let ink = super::super::tokens_for(cx.system_dark(), desk.settings.theme);
        return view(desk, &ink);
    }
    let page = view(desk, &super::super::phone::page_look(desk));
    rune::col()
        .w_full()
        .h_full()
        .child(rune::el().w_full().h(super::super::phone::top_bar_slot()))
        .child(rune::col().grow(1.0).w_full().min_h(0.0).child(page))
}

fn runtime(size: (f32, f32), phone: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window().with_phone(phone);
    desk.settings.theme = crate::theme::find("catppuccin-latte");
    let mut rt = crate::test_support::runtime(desk, surface, size, Env::new(false, 1.0));
    rt.on_key = Some(Desk::key);
    rt.frame(0.0);
    rt
}

fn near(actual: Option<rune::Color>, expected: rune::Color) -> bool {
    actual.is_some_and(|color| {
        (color.r - expected.r).abs() < 1e-3
            && (color.g - expected.g).abs() < 1e-3
            && (color.b - expected.b).abs() < 1e-3
            && (color.a - expected.a).abs() < 1e-3
    })
}

fn child_words(rt: &Runtime<Desk>, row_key: &str, words: &str) -> rune::ElementInfo {
    let elements = rt.elements();
    let row = elements
        .iter()
        .find(|e| e.key.as_deref() == Some(row_key))
        .unwrap_or_else(|| panic!("missing row {row_key}"));
    let prefix = format!("{}/", row.path);
    elements
        .into_iter()
        .find(|e| e.path.starts_with(&prefix) && e.text.as_deref() == Some(words))
        .unwrap_or_else(|| panic!("{row_key} has no text {words:?}"))
}

fn card_for(elements: &[rune::ElementInfo], row_key: &str, t: &Tokens) -> rune::ElementInfo {
    let row = elements
        .iter()
        .find(|e| e.key.as_deref() == Some(row_key))
        .unwrap_or_else(|| panic!("missing row {row_key}"));
    let mut at = row.parent;
    while let Some(index) = at {
        let e = &elements[index];
        if e.clips && (e.radius - t.radius.md).abs() < 0.01 {
            return e.clone();
        }
        at = e.parent;
    }
    panic!("{row_key} has no grouped card");
}

#[test]
fn desktop_rail_separates_groups_and_marks_selection_hover_and_focus() {
    let mut rt = runtime((1100.0, 720.0), false);
    settle_frames(&mut rt, 2, 1.0);
    let t = crate::ui::tokens_for(false, crate::theme::find("catppuccin-latte"));
    let text = t.roles.text.text.paint();
    let dim = t.roles.text.dim.paint();

    let appearance = rect(&rt, Category::Appearance.key());
    let terminal = rect(&rt, Category::Terminal.key());
    let notifications = rect(&rt, Category::Notifications.key());
    let hosts = rect(&rt, Category::RemoteHosts.key());
    let row_gap = terminal[1] - (appearance[1] + appearance[3]);
    let group_gap = hosts[1] - (notifications[1] + notifications[3]);
    assert!(
        appearance[3] >= t.space.s12,
        "rail rows keep their height: {appearance:?}"
    );
    assert!(
        group_gap > row_gap + t.space.s1,
        "category groups breathe: within {row_gap}, between {group_gap}"
    );

    let selected = crate::ui::element(&rt, Category::Appearance.key());
    let unselected = crate::ui::element(&rt, Category::Terminal.key());
    assert!(selected.item_selected && !unselected.item_selected);
    assert_eq!(selected.description.as_deref(), Some("Current category"));
    assert_eq!(unselected.description, None);
    let selected_title = child_words(&rt, Category::Appearance.key(), Category::Appearance.name());
    let unselected_title = child_words(&rt, Category::Terminal.key(), Category::Terminal.name());
    assert!(near(selected_title.text_color, text));
    assert!(near(unselected_title.text_color, dim));
    let selected_weight = selected_title
        .text_style
        .as_ref()
        .expect("title type")
        .weight;
    let unselected_weight = unselected_title
        .text_style
        .as_ref()
        .expect("title type")
        .weight;
    assert_eq!(
        selected_weight, unselected_weight,
        "selection keeps glyph advances stable"
    );

    // Hover washes the row and lifts its label while leaving selection put.
    let [x, y, w, h] = terminal;
    rt.pointer_move(x + w / 2.0, y + h / 2.0);
    settle_frames(&mut rt, 2, 1.0);
    let hovered = crate::ui::element(&rt, Category::Terminal.key());
    assert!(hovered.hover > 0.5, "hover wash is live: {}", hovered.hover);
    assert!(!hovered.item_selected, "hover does not steal selection");
    assert!(near(
        child_words(&rt, Category::Terminal.key(), Category::Terminal.name()).text_color,
        text
    ));
    rt.pointer_move(0.0, 0.0);
    settle_frames(&mut rt, 2, 1.0);
    assert!(
        near(
            child_words(&rt, Category::Terminal.key(), Category::Terminal.name()).text_color,
            dim
        ),
        "leaving the row returns its quiet ink"
    );

    // Keyboard focus lifts the mark without selecting it; Space selects it.
    rt.update(|_, tx| tx.focus(Category::Terminal.key(), true));
    settle_frames(&mut rt, 2, 1.0);
    let focused = crate::ui::element(&rt, Category::Terminal.key());
    assert!(focused.focused && focused.focus_visible);
    assert!(!focused.item_selected, "focus does not steal selection");
    assert!(near(
        child_words(&rt, Category::Terminal.key(), Category::Terminal.name()).text_color,
        text
    ));
    rt.key(crate::keys::plain(rune::Key::Text(" ".into())));
    settle_frames(&mut rt, 2, 1.0);
    assert_eq!(rt.state.settings_ui.category, Some(Category::Terminal));
    assert!(crate::ui::element(&rt, Category::Terminal.key()).item_selected);
}

#[test]
fn phone_category_groups_sit_in_quiet_cards_with_group_spacing() {
    for size in [(393.0, 852.0), (320.0, 568.0)] {
        let mut rt = runtime(size, true);
        settle_frames(&mut rt, 2, 1.0);
        let page = super::super::phone::page_look(&rt.state);
        let t: &Tokens = &page;
        let elements = rt.elements();
        let appearance = card_for(&elements, Category::Appearance.key(), t);
        let notifications = card_for(&elements, Category::Notifications.key(), t);
        let hosts = card_for(&elements, Category::RemoteHosts.key(), t);
        let labs = card_for(&elements, Category::Labs.key(), t);
        assert_eq!(
            appearance.path, notifications.path,
            "first group shares a card"
        );
        assert_ne!(appearance.path, hosts.path, "remote hosts stand apart");
        assert_ne!(hosts.path, labs.path, "advanced destinations stand apart");
        let edge = if t.increased_contrast || t.forced {
            t.roles.border.control
        } else {
            t.roles.border.muted
        };
        for card in [&appearance, &hosts, &labs] {
            assert!(near(card.effective_fill, t.roles.layer.sidebar.paint()));
            assert!(near(card.border_color, edge.paint()));
            assert!(
                (card.radius - t.radius.md).abs() < 0.01,
                "{:?}",
                card.radius
            );
        }

        let terminal = rect(&rt, Category::Terminal.key());
        let notifications_row = rect(&rt, Category::Notifications.key());
        let hosts_row = rect(&rt, Category::RemoteHosts.key());
        let within_gap = notifications_row[1] - (terminal[1] + terminal[3]);
        let between_gap = hosts_row[1] - (notifications_row[1] + notifications_row[3]);
        assert!(
            between_gap > within_gap + t.space.s3,
            "{size:?}: group break {between_gap} must clear row gap {within_gap}"
        );
        for category in [Category::Appearance, Category::RemoteHosts, Category::Labs] {
            let row = crate::ui::element(&rt, category.key());
            let card = card_for(&rt.elements(), category.key(), t);
            assert!(
                row.rect[0] >= card.rect[0] - 0.5
                    && row.rect[0] + row.rect[2] <= card.rect[0] + card.rect[2] + 0.5
            );
            assert!(
                row.rect[1] >= card.rect[1] - 0.5
                    && row.rect[1] + row.rect[3] <= card.rect[1] + card.rect[3] + 0.5
            );
            assert!(row.rect[2] >= t.space.touch_min && row.rect[3] >= t.space.touch_min);
        }
    }
}

#[test]
fn search_lifts_its_glyph_and_keeps_content_gutters_in_both_forms() {
    for (phone, size) in [(false, (1100.0, 720.0)), (true, (393.0, 852.0))] {
        let mut rt = runtime(size, phone);
        settle_frames(&mut rt, 2, 1.0);
        let expected = |t: &Tokens| (t.roles.text.dim.paint(), t.roles.accent.accent_text.paint());
        let (dim, accent) = if phone {
            let page = super::super::phone::page_look(&rt.state);
            expected(&page)
        } else {
            let look = crate::ui::tokens_for(false, crate::theme::find("catppuccin-latte"));
            expected(&look)
        };
        let glyph = crate::ui::element(&rt, "settings-search-glyph");
        assert!(near(glyph.text_color, dim), "resting search glyph");
        let resting = rect(&rt, "settings-query");
        rt.update(|d, tx| {
            d.settings_ui.query = rune::TextEdit::new("theme");
            tx.instant();
        });
        settle_frames(&mut rt, 2, 1.0);
        assert_eq!(
            rect(&rt, "settings-query"),
            resting,
            "the clear button must not move the editor"
        );
        let glyph = crate::ui::element(&rt, "settings-search-glyph");
        assert!(
            near(glyph.text_color, accent),
            "typing lifts the search glyph to the accent"
        );
        if phone {
            assert!(rt.find(Category::Appearance.key()).is_none());
            assert!(rt.find("settings-result-count").is_none());
        } else {
            let summary = crate::ui::element(&rt, "settings-result-count");
            assert_eq!(summary.role, "status");
            assert!(
                summary
                    .text
                    .as_deref()
                    .is_some_and(|t| t.contains("result"))
            );
            let first = crate::ui::element(&rt, "settings-theme");
            assert!(
                (summary.rect[0] - first.rect[0]).abs() < 0.5,
                "result count and rows share their content gutter: {:?} vs {:?}",
                summary.rect,
                first.rect
            );
            assert!(
                summary.rect[1] + summary.rect[3] <= first.rect[1],
                "result count leads the rows"
            );
            assert!(
                rt.elements()
                    .iter()
                    .all(|e| e.key.as_deref() != Some("settings-rail-selection")),
                "search clears the rail selection"
            );
        }
    }
}
