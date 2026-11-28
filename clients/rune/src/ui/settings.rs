//! Settings has its own quiet surface and navigation, not a second palette.
//!
//! Desktop pairs a category rail with a continuous reading surface. The
//! phone gives each level its own full-bleed page. Both use the window's [`Tokens`].

use super::tokens::layout::SETTINGS as GEOMETRY;
use crate::ui::tokens::Voice;
use rune::{El, TextStyle, col, el, row, text, text_input};
use rune_kit::{IconButton, IconButtonVariant};

use super::tokens::{Paint, Tier, Tokens};
use super::{icons, pressable, updates};
use crate::desk::{Desk, SettingsCategory as Category};

mod controls;
mod entries;
mod theme_row;

pub(super) use controls::{Toggle, grown, kit_button, section, toggle};

/// Primary copy: a row's title. The phone reads a size up, `lead` for
/// `body` (the phone type bumps onto roles).
pub(super) fn primary(desk: &Desk, t: &Tokens) -> TextStyle {
    if desk.phone.is_some() {
        t.ty.lead
    } else {
        t.ty.body
    }
}

/// Secondary copy: a row's detail or value; `body` on the phone for
/// `caption`.
pub(super) fn secondary(desk: &Desk, t: &Tokens) -> TextStyle {
    if desk.phone.is_some() {
        t.ty.body
    } else {
        t.ty.caption
    }
}

/// A section's heading type: `label` a weight up.
pub(super) fn heading_type(desk: &Desk, t: &Tokens) -> TextStyle {
    let base = if desk.phone.is_some() {
        t.ty.body
    } else {
        t.ty.label
    };
    base.semibold()
}

/// The search field, styled like a kit `TextInput` (control outline,
/// `radius.sm`) around Rune's native editor, which keeps the app-owned
/// history and the 44 pt target the phone needs.
fn search(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let style = primary(desk, t);
    let height = s.touch_min.max(style.line_px());
    let field = text_input(&desk.settings_ui.query, style)
        .key("settings-query")
        .label("Search settings")
        .single_line()
        .min_h(height)
        // Native input lays out from its top inset, not the row's alignment.
        // Center the line in the full target.
        .py((height - style.line_px()) / 2.0)
        .grow(1.0)
        .min_w(0.0)
        .color(t.roles.text.text.paint())
        .placeholder("Search", t.roles.text.dim.paint())
        .on_edit(|d: &mut Desk| &mut d.settings_ui.query)
        .on_input_key(Desk::settings_field_key)
        .on_input_change(|d: &mut Desk, tx| d.settings_search_edited(tx));
    row()
        .w_full()
        .min_h(height)
        .pl(s.s4)
        .pr(s.s1)
        .gap(s.s2)
        .items_center()
        .radius(t.radius.sm)
        .fill(t.roles.layer.sidebar.paint())
        .border(s.hairline, t.roles.border.control.paint())
        .child(
            rune::icon(&icons::SEARCH, t.icon.grid)
                .color(t.roles.text.dim.paint())
                .a11y_hidden(),
        )
        .child(field)
        .children((!desk.settings_ui.query.text.is_empty()).then(|| {
            IconButton::new(&icons::CLOSE)
                .variant(IconButtonVariant::Ghost)
                .label("Clear search")
                .on_press_tx(Desk::clear_settings_search)
                .build(&t.kit)
                .key("settings-clear")
                .min_w(s.touch_min)
                .min_h(s.touch_min)
                .preserve_focus_on_press(true)
        }))
}

fn category_icon(category: Category, t: &Tokens) -> El {
    let glyph = match category {
        Category::Appearance => &icons::SIDEBAR,
        Category::Terminal => &icons::PROMPT,
        Category::Notifications => &icons::INBOX,
        Category::RemoteHosts => &icons::PAD,
        Category::Developer => &icons::KEYBOARD,
        Category::Labs => &icons::BOLT,
        Category::About => &icons::MORE,
    };
    rune::icon(glyph, t.icon.grid)
        .color(t.roles.text.dim.paint())
        .a11y_hidden()
}

fn category_row(category: Category, desk: &Desk, t: &Tokens, phone: bool) -> El {
    let s = &t.space;
    let selected = desk.settings_ui.category.unwrap_or(Category::Appearance) == category;
    let mut item = pressable(category.key(), t)
        .w_full()
        .min_h(if phone { s.s12 + s.s2 } else { s.s12 })
        .py(if phone { s.s2 } else { 0.0 })
        .px(if phone { s.s4 } else { s.s3 })
        .gap(s.s3)
        .items_center()
        .radius(t.radius.sm)
        .focusable(true)
        .role("button")
        .label(category.name())
        .on_press(move |d: &mut Desk| d.settings_category(category))
        .child(category_icon(category, t))
        .child(category_copy(category, desk, t, phone));
    if phone {
        item = item
            .a11y_value(entries::category_value(category, desk))
            .child(
                rune::icon(&icons::CHEVRON_RIGHT, t.icon.size.md)
                    .color(t.roles.text.dim.paint())
                    .a11y_hidden(),
            );
    } else if selected {
        item = super::lifted(item, t).focus_selected(true);
    }
    item
}

fn category_copy(category: Category, desk: &Desk, t: &Tokens, phone: bool) -> El {
    let title = text(category.name())
        .font(primary(desk, t))
        .color(t.roles.text.text.paint())
        .wrap();
    if !phone {
        return title.grow(1.0).min_w(0.0).a11y_hidden();
    }
    let value = text(entries::category_value(category, desk))
        .font(secondary(desk, t))
        .color(t.roles.text.dim.paint())
        .wrap_anywhere();
    if t.type_scale >= super::tokens::layout::PHONE.stacked_title_scale {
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

fn categories(desk: &Desk, t: &Tokens) -> El {
    let last: &[Category] = if desk.developer_mode {
        &[Category::Developer, Category::Labs, Category::About]
    } else {
        &[Category::Developer, Category::About]
    };
    let groups: [&[Category]; 3] = [
        &[
            Category::Appearance,
            Category::Terminal,
            Category::Notifications,
        ],
        &[Category::RemoteHosts],
        last,
    ];
    col()
        .w_full()
        .gap(t.space.section)
        .children(groups.into_iter().map(|group| {
            controls::rows(
                group
                    .iter()
                    .map(|c| category_row(*c, desk, t, true))
                    .collect(),
                t,
            )
        }))
}

fn large_phone_text(desk: &Desk, t: &Tokens) -> bool {
    desk.phone.is_some() && t.type_scale >= super::tokens::layout::PHONE.stacked_title_scale
}

fn detail(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let searching = !desk.settings_ui.query.text.trim().is_empty();
    if !searching && desk.phone.is_some() && desk.settings_ui.category.is_none() {
        return categories(desk, t);
    }
    let groups = entries::matching(desk);
    let mut body = col().w_full().gap(s.section);
    if groups.is_empty() {
        return no_results(desk, t);
    }
    // At accessibility sizes the keyboard and editor can leave only one
    // line for results. Put the first setting there when it's the only group.
    let show_group = !searching || !large_phone_text(desk, t) || groups.len() > 1;
    for (category, entries) in groups {
        let rows = entries
            .into_iter()
            .map(|entry| entry.view(desk, t))
            .collect();
        body = body.child(
            col()
                .w_full()
                .gap(s.s1)
                .children(
                    show_group.then(|| category_heading(category, searching, desk, t).px(s.s4)),
                )
                .child(controls::rows(rows, t)),
        );
        if category == Category::Appearance && !searching {
            body = body.child(controls::preview(desk, t));
        }
    }
    body
}

fn category_heading(category: Category, searching: bool, desk: &Desk, t: &Tokens) -> El {
    let heading = section(category.name(), t).wrap();
    if searching {
        heading.font(heading_type(desk, t))
    } else {
        heading
            .font(if desk.phone.is_some() {
                t.ty.body.medium()
            } else {
                t.ty.lead.medium()
            })
            .color(t.roles.text.text.paint())
    }
}

fn no_results(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    col()
        .key("settings-no-results")
        .w_full()
        .px(s.s4)
        .py(s.s6)
        .gap(s.s2)
        .child(
            text("No matching settings")
                .font(primary(desk, t).medium())
                .color(t.roles.text.text.paint())
                .role("heading")
                .level(2)
                .wrap(),
        )
        .child(
            text("Try a setting name or value, such as “theme” or “100%”.")
                .font(secondary(desk, t))
                .color(t.roles.text.dim.paint())
                .wrap(),
        )
}

/// The sheet's close: kit `IconButton`, ghost, as every sheet's is; no
/// rest fill (`wash.current` is the keyboard cursor's).
fn close(t: &Tokens) -> El {
    let side = t.space.touch_min;
    super::icon_press(
        &icons::CLOSE,
        "Close",
        "settings-close",
        t,
        Desk::close_settings,
    )
    .min_w(side)
    .min_h(side)
}

fn title(t: &Tokens) -> El {
    text("Settings")
        .font(t.ty.title)
        .color(t.roles.text.text.paint())
        .role("heading")
        .level(1)
}

fn heading(desk: &Desk, t: &Tokens) -> El {
    if desk.phone.is_some() {
        return phone_heading(desk, t);
    }
    let s = &t.space;
    row()
        .w_full()
        .min_h(s.s12)
        .px(s.s4)
        .py(s.s1)
        .gap(s.s3)
        .items_center()
        .child(title(t).font(t.ty.lead.medium()))
        .child(el().grow(1.0))
        .child(close(t))
}

/// Back leads only where there is a level to go back to; Close always ends
/// the row, where every phone page keeps its close. A swipe in from the
/// left edge goes back, or at the top level closes.
fn phone_heading(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let back = desk.phone.is_some() && desk.settings_ui.category.is_some();
    let close = super::phone::close_button(desk, "settings-close", "Close", t)
        .focusable(true)
        .on_press(Desk::close_settings);
    row()
        .w_full()
        .h(s.s16)
        .px(s.s4)
        .gap(s.s3)
        .items_center()
        .child(if back {
            super::phone::back_button(desk, "settings-back", "Back to Settings", t)
                .focusable(true)
                .on_press(Desk::settings_back)
        } else {
            el().size(s.touch_min, s.touch_min)
        })
        // Every sheet's title type, capped as theirs is, so at the largest
        // text sizes the close keeps its place on the trailing margin.
        .child(
            el().grow(1.0).min_w(0.0).center().child(
                title(t)
                    .font(super::phone::sheet::title_type(t))
                    .min_w(0.0)
                    .truncate(),
            ),
        )
        .child(close)
}

/// A quieter top edge below the heading, and a stronger cue toward more
/// content below. Keyboard-revealed controls stop clear of either fade.
fn overflow_fade(t: &Tokens) -> rune::ScrollFade {
    rune::ScrollFade::strength(t.space.s4).with_end(rune::ScrollFade::strength(t.space.s6).linear())
}

/// The scroller: on a phone each level is its own, keyed apart, so a
/// category opens at its top, the list comes back where it was left, and
/// a level going in slides over the one it leaves.
fn scroller(desk: &Desk, t: &Tokens) -> El {
    let content = content(desk, t).key(desk.settings_scroller());
    if desk.phone.is_none() {
        return content;
    }
    let deeper = desk.settings_ui.category.is_some();
    let content = content.transition(super::phone::motion::level(deeper, t));
    if deeper {
        // A level is a page of its own: opaque, and over the list it
        // covers as it comes in and as it goes back out.
        return content.fill(t.roles.layer.raised.paint()).paint_order(1);
    }
    content
        .on_scroll_offset(desk.settings_ui.list_scroll.follow())
        .on_layout_tx(|d: &mut Desk, _, tx| d.restore_settings_list(tx))
}

fn content(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .scroll_fade(overflow_fade(t))
        .scroll_margin(s.s6)
        .child(
            col().w_full().padding(s.s4).gap(s.s4)
            // A search must never conceal an update failure or protocol warning.
            .children(updates::warnings(desk, t))
            .child(detail(desk, t)),
        )
}

/// A phone's Settings is a level in from the terminal: the page comes
/// opaque from the trailing edge over the terminal it replaces, and a
/// swipe from the leading edge, or its close, takes it back out. Its
/// holder adds no entrance of its own (Rune plays an entering effect only
/// where its parent's did not), so the page's slide is what plays, while
/// the stage under it lands in place ([`Desk::settings_settling`]) and what
/// it replaces fades where it stood.
fn phone(desk: &Desk, t: &Tokens) -> El {
    let ground = t.roles.layer.raised.paint();
    let search_inset = if large_phone_text(desk, t) {
        t.space.s2
    } else {
        t.space.s3
    };
    col()
        .key("settings-scrim")
        // Over the stage and up over the top bar's slot, which holds the
        // stage still while the page comes and goes.
        .pin(
            Some(0.0),
            Some(-super::phone::top_bar_slot()),
            Some(0.0),
            Some(0.0),
        )
        .modal_tx(true, Desk::settings_escape)
        .label("Settings")
        // It arrives as nothing, leaving the entrance to the page; the page
        // goes as part of it, so it leaves as the page would.
        .transition(super::phone::motion::holding(super::phone::motion::level(true, t)))
        // Over the terminal it replaces, which fades where it stood.
        .paint_order(1)
        .child(super::phone::swipeable(
            desk,
            col()
                .key("settings")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                // Square: it fills the screen, and its levels slide inside it.
                .clip_rounded(0.0)
                .fill(ground)
                .transition(super::phone::motion::level(true, t))
                .child(heading(desk, t))
                .child(scroller(desk, t))
                .child(
                    el().w_full()
                        .px(t.space.s4)
                        .py(search_inset)
                        .child(search(desk, t)),
                ),
            crate::desk::phone::dismiss::Away::Settings,
            t,
        ))
}

fn desktop(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let rule = t.roles.border.base.paint();
    let rail = col()
        .key("settings-navigation")
        .w(GEOMETRY.rail_w)
        .h_full()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .scroll_fade(overflow_fade(t))
        .scroll_margin(s.s6)
        .padding(s.s2)
        .gap(s.s1)
        .role("navigation")
        .label("Settings categories")
        .children(Category::shown(desk.developer_mode).map(|c| category_row(c, desk, t, false)));
    let panel = col()
        .key("settings")
        .w_full()
        .max_w(GEOMETRY.sheet_w)
        .h_full()
        .max_h(GEOMETRY.sheet_h)
        .min_h(0.0)
        .radius(t.radius.lg)
        .clip_rounded(t.radius.lg)
        .fill(t.roles.layer.sidebar.paint())
        .transition(t.enter())
        .child(heading(desk, t))
        .child(rune::rule(s.hairline, rule).w_full())
        .child(
            row().w_full().grow(1.0).min_h(0.0).child(rail).child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    // Leave the panel's inside rim clear of the detail fill.
                    .mr(s.hairline)
                    .mb(s.hairline)
                    .fill(t.roles.layer.raised.paint())
                    .child(
                        el().w_full()
                            .px(s.s4)
                            .pt(s.s3)
                            .pb(s.s2)
                            .child(search(desk, t)),
                    )
                    .child(scroller(desk, t)),
            ),
        );
    // Clearing a search moves its results, so the dismissal needs the Tx.
    super::scrim(
        col().key("settings-scrim").padding(s.s8).center(),
        "Settings",
        None,
        t,
    )
    .modal_tx(true, Desk::settings_escape)
    .child(t.elevate_framed(panel, Tier::Overlay))
}

pub fn view(desk: &Desk, p: &Tokens) -> El {
    let t = p;
    match desk.phone {
        Some(_) => phone(desk, t),
        None => desktop(desk, t),
    }
}

#[cfg(test)]
mod tests;
