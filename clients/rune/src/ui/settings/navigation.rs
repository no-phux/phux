use super::*;

/// The destinations, spaced in three quiet groups: everyday settings,
/// remote access, and the advanced tail.
pub(super) const CATEGORY_GROUPS: [&[Category]; 3] = [
    &[
        Category::Appearance,
        Category::Terminal,
        Category::Notifications,
    ],
    &[Category::RemoteHosts],
    &[Category::Labs, Category::Developer, Category::About],
];

fn category_icon(category: Category, selected: bool, t: &Tokens) -> El {
    let glyph = match category {
        Category::Appearance => &icons::SIDEBAR,
        Category::Terminal => &icons::PROMPT,
        Category::Notifications => &icons::INBOX,
        Category::RemoteHosts => &icons::PAD,
        Category::Developer => &icons::KEYBOARD,
        Category::Labs => &icons::BOLT,
        Category::About => &icons::MORE,
    };
    let icon = rune::icon(glyph, t.icon.grid).a11y_hidden();
    if selected {
        icon.color(t.roles.accent.accent_text.paint())
    } else {
        // Under the pointer or keyboard focus the mark lifts to the title's
        // ink, as the palette's and tabs' marks do.
        icon.color(t.roles.text.dim.paint())
            .group_color(t.roles.text.text.paint())
    }
}

pub(super) fn category_row(category: Category, desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let item = pressable(category.key(), t)
        .w_full()
        .min_h(s.touch_min)
        .py(s.s1)
        .px(s.s4)
        .gap(s.s3)
        .items_center()
        .radius(t.radius.md)
        .continuous_corners()
        .hover_group()
        .focusable(true)
        .role("button")
        .label(category.name())
        .on_press(move |d: &mut Desk| d.settings_category(category))
        .child(category_icon(category, false, t))
        .child(category_copy(category, desk, t));
    crate::ui::rows::inset_ring(item, t)
        .a11y_value(entries::category_value(category, desk))
        .child(
            crate::ui::rows::disclosure(true, t.icon.size.sm, t)
                .group_color(t.roles.text.dim.paint()),
        )
}

fn category_copy(category: Category, desk: &Desk, t: &Tokens) -> El {
    let ink = t.roles.text.text;
    let title = text(category.name())
        // Let ink and the selection pill move; keep glyph positions stable.
        .font(primary(t))
        .color(ink.paint())
        .wrap();
    let value = text(entries::category_value(category, desk))
        .font(secondary(t))
        .color(t.roles.text.dim.paint())
        .wrap_anywhere();
    if t.large_text() {
        return col()
            .grow(1.0)
            .min_w(0.0)
            .gap(t.space.s1)
            .child(title)
            .child(value)
            .a11y_hidden();
    }
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(t.space.s2)
        .flex_wrap()
        .items_center()
        .child(
            title
                .w(GEOMETRY.phone_title_min)
                .min_w(GEOMETRY.phone_title_min)
                .grow(1.0),
        )
        .child(value.max_w(GEOMETRY.phone_value_max))
        .a11y_hidden()
}

/// A phone's group of destinations: one quiet inset card on the page ground,
/// so each group reads as a unit while rows keep their touch targets and rules.
fn category_card(rows: El, t: &Tokens) -> El {
    let edge = if t.increased_contrast || t.forced {
        t.roles.border.control
    } else {
        t.roles.border.muted
    };
    col()
        .w_full()
        .radius(t.radius.md)
        .continuous_corners()
        .clip_rounded(t.radius.md)
        .fill(t.roles.layer.sidebar.paint())
        .border(t.space.hairline, edge.paint())
        .child(rows)
}

pub(super) fn categories(desk: &Desk, t: &Tokens) -> El {
    col()
        .w_full()
        .gap(t.space.s4)
        .children(CATEGORY_GROUPS.into_iter().map(|group| {
            let rows = group
                .iter()
                .copied()
                .map(|category| category_row(category, desk, t))
                .collect();
            category_card(controls::rows(rows, t), t)
        }))
}
