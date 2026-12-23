use super::*;

/// The destinations, spaced in three quiet groups: everyday settings,
/// remote access, and the advanced tail.
pub(super) const CATEGORY_GROUPS: [&[Category]; 3] = [
    &[
        Category::Appearance,
        Category::Terminal,
        Category::Keyboard,
        Category::Notifications,
    ],
    &[Category::RemoteHosts],
    &[Category::Labs, Category::Developer, Category::About],
];

fn category_icon(category: Category, selected: bool, t: &Tokens) -> El {
    let glyph = match category {
        Category::Appearance => &icons::SIDEBAR,
        Category::Terminal => &icons::PROMPT,
        Category::Keyboard => &icons::COMMAND,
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

/// The rail marks `category` only while browsing, never during a search.
fn category_selected(category: Category, desk: &Desk, phone: bool) -> bool {
    if phone || query_active(desk) {
        return false;
    }
    desk.settings_ui.category.unwrap_or(Category::Appearance) == category
}

pub(super) fn category_row(category: Category, desk: &Desk, t: &Tokens, phone: bool) -> El {
    let s = &t.space;
    let selected = category_selected(category, desk, phone);
    let radius = if phone { t.radius.md } else { t.radius.sm };
    // The rail's selection slides between categories, as the tabs' does,
    // under the row's icon and name.
    let pill = (!phone)
        .then(|| crate::ui::rows::selection_slot(selected, "settings-rail-selection", radius, t));
    let item = pressable(category.key(), t)
        .w_full()
        .min_h(if phone { s.touch_min } else { s.s12 })
        .py(if phone { s.s1 } else { 0.0 })
        .px(if phone { s.s4 } else { s.s3 })
        .gap(s.s3)
        .items_center()
        .radius(radius)
        .hover_group()
        .focusable(true)
        .role("button")
        .label(category.name())
        .on_press(move |d: &mut Desk| d.settings_category(category))
        .children(pill)
        .child(category_icon(category, selected, t))
        .child(category_copy(category, desk, t, phone, selected));
    let item = if phone {
        item.continuous_corners()
    } else {
        item
    };
    let item = crate::ui::rows::inset_ring(item, t);
    if phone {
        return item
            .a11y_value(entries::category_value(category, desk))
            .child(
                crate::ui::rows::disclosure(true, t.icon.size.sm, t)
                    .group_color(t.roles.text.dim.paint()),
            );
    }
    let item = item.focus_selected(selected);
    if selected {
        item.description("Current category")
    } else {
        item
    }
}

/// The rail's title: selected takes body ink, while the rest wait in quiet
/// ink and lift under the pointer or keyboard focus.
fn rail_title(title: El, selected: bool, t: &Tokens) -> El {
    let title = title.grow(1.0).min_w(0.0).a11y_hidden();
    if selected {
        title
    } else {
        title.group_color(t.roles.text.text.paint())
    }
}

fn category_copy(category: Category, desk: &Desk, t: &Tokens, phone: bool, selected: bool) -> El {
    let ink = if phone || selected {
        t.roles.text.text
    } else {
        t.roles.text.dim
    };
    let title = text(category.name())
        // Let ink and the selection pill move; keep glyph positions stable.
        .font(primary(t))
        .color(ink.paint())
        .wrap();
    if !phone {
        return rail_title(title, selected, t);
    }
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
                .filter(|category| category.on_phone())
                .map(|category| category_row(category, desk, t, true))
                .collect();
            category_card(controls::rows(rows, t), t)
        }))
}
