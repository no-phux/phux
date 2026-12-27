//! Settings navigation's hierarchy, selected/hover/keyboard states, search
//! framing and grouped phone surfaces, through the real view and tokens.

use super::*;
use crate::test_support::drive::{rect, settle_frames};
use crate::ui::tokens::Paint;
use rune::{Cx, El, Env, Runtime};

fn surface(desk: &Desk, _: &mut Cx<Desk>) -> El {
    let page = view(desk, &super::super::phone::page_look(desk));
    rune::col()
        .w_full()
        .h_full()
        .child(rune::el().w_full().h(super::super::phone::top_bar_slot()))
        .child(rune::col().grow(1.0).w_full().min_h(0.0).child(page))
}

fn runtime(size: (f32, f32)) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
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
fn phone_category_groups_sit_in_quiet_cards_with_group_spacing() {
    for size in [(393.0, 852.0), (320.0, 568.0)] {
        let mut rt = runtime(size);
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
fn search_lifts_its_glyph_and_leaves_the_editor_in_place() {
    let mut rt = runtime((393.0, 852.0));
    settle_frames(&mut rt, 2, 1.0);

    let page = super::super::phone::page_look(&rt.state);
    let (dim, accent) = (
        page.roles.text.dim.paint(),
        page.roles.accent.accent_text.paint(),
    );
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
    assert!(rt.find(Category::Appearance.key()).is_none());
    assert!(rt.find("settings-result-count").is_none());
}
