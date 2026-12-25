//! Settings has its own quiet surface and navigation, not a second palette.
//!
//! Desktop pairs a category rail with a continuous reading surface. The
//! phone gives each level its own full-bleed page. Both use the window's [`Tokens`].

use super::phone::{close_button, inline_button, navigation::page_header, settings_level};
use super::tokens::layout::SETTINGS as GEOMETRY;
use rune::{El, TextStyle, col, el, row, text, text_input};
use rune_kit::{IconButton, IconButtonVariant};

use super::tokens::{Paint, SheetWidth, Tokens};
use super::{Field, Level, Sheet, empty_state, form_type, heading, icons, pressable, updates};
use crate::desk::{Desk, SettingsCategory as Category};

mod controls;
mod entries;

pub(super) use controls::{Toggle, toggle};
pub(crate) use entries::{
    palette_aliases as setting_aliases, palette_items as setting_items, palette_run as run_setting,
};

/// Primary copy: a row's title. A touch form reads a size up, `lead` for
/// `body`.
pub(super) fn primary(t: &Tokens) -> TextStyle {
    if t.touch() { t.ty.lead } else { t.ty.body }
}

/// Secondary copy: a row's detail or value; `body` under touch for
/// `caption`.
pub(super) fn secondary(t: &Tokens) -> TextStyle {
    if t.touch() { t.ty.body } else { t.ty.caption }
}

/// Whether a search query is active. Whitespace alone leaves the category
/// list in place.
fn query_active(desk: &Desk) -> bool {
    !desk.settings_ui.query.text.trim().is_empty()
}

/// The search field: the one field frame around Rune's native editor,
/// which keeps the app-owned history, at the 44 pt target on every form.
fn search(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let style = primary(t);
    let glyph = if query_active(desk) {
        t.roles.accent.accent_text.paint()
    } else {
        t.roles.text.dim.paint()
    };
    let field = text_input(&desk.settings_ui.query, style)
        .key("settings-query")
        .label("Search settings")
        .single_line()
        .grow(1.0)
        .color(t.roles.text.text.paint())
        .placeholder(
            if t.touch() {
                "Search"
            } else {
                "Search all settings"
            },
            t.roles.text.dim.paint(),
        )
        .on_edit(|d: &mut Desk| &mut d.settings_ui.query)
        .on_input_key(Desk::settings_field_key)
        .on_input_change(|d: &mut Desk, tx| d.settings_search_edited(tx));
    let frame = Field {
        fill: Some(t.roles.layer.sidebar.paint()),
        touch: true,
        enabled: true,
    };
    frame
        .shell(t)
        .focus_visible_within_ring(s.hairline, -s.hairline, t.roles.border.focus.paint())
        .focus_within_ring_except("settings-clear")
        .child(
            rune::icon(&icons::SEARCH, t.icon.grid)
                .key("settings-search-glyph")
                .color(glyph)
                .a11y_hidden(),
        )
        .child(frame.fit(field, style, t))
        // Reserve the clear target so typing the first character or clearing
        // the last one never resizes the editor under its caret.
        .child(if desk.settings_ui.query.text.is_empty() {
            el().size(s.touch_min, s.touch_min)
                .opacity(rune::Color::TRANSPARENT.a)
                .inert()
                .a11y_hidden()
        } else {
            IconButton::new(&icons::CLOSE)
                .variant(IconButtonVariant::Ghost)
                .label("Clear search")
                .on_press(Desk::clear_settings_search)
                .build(&t.kit)
                .key("settings-clear")
                .transition(super::motion::fade_on(t.motion.select, t))
                .min_w(s.touch_min)
                .min_h(s.touch_min)
                .preserve_focus_on_press(true)
        })
}

mod navigation;
use navigation::{CATEGORY_GROUPS, categories, category_row};
fn large_phone_text(t: &Tokens) -> bool {
    t.touch() && t.large_text()
}

/// Search already groups results by category. Keep it compact and retain
/// the continuous list on phones, including at accessibility text sizes.
fn setting_rows(entries: &[entries::Entry], desk: &Desk, t: &Tokens, searching: bool) -> El {
    let rows = |items: &[entries::Entry]| {
        controls::rows(items.iter().map(|entry| entry.view(desk, t)).collect(), t)
    };
    if t.touch() || searching {
        return rows(entries);
    }
    let sections = entries.chunk_by(|a, b| a.group() == b.group());
    col()
        .w_full()
        .gap(t.space.section)
        .children(sections.map(|items| {
            let Some(title) = items[0].group() else {
                return rows(items);
            };
            col()
                .w_full()
                .gap(t.space.s1)
                .child(heading(Level::Group, title, false, t).wrap().px(t.space.s4))
                .child(rows(items))
        }))
}

fn result_summary(count: usize, categories: usize, t: &Tokens) -> El {
    let summary = match (count, categories) {
        (1, _) => "1 result".to_owned(),
        (_, 1) => format!("{count} results"),
        (_, n) => format!("{count} results in {n} categories"),
    };
    text(summary)
        .key("settings-result-count")
        .role("status")
        .font(t.ty.caption)
        .color(t.roles.text.dim.paint())
        .px(t.space.s4)
        .wrap()
}

fn detail(desk: &Desk, t: &Tokens) -> El {
    let searching = query_active(desk);
    if !searching && desk.phone.is_some() && desk.settings_ui.category.is_none() {
        return categories(desk, t);
    }
    let groups = entries::matching(desk);
    if groups.is_empty() {
        return no_results(t);
    }
    let body = category_list(desk, t, searching, &groups);
    if searching && !t.touch() {
        let count = groups.iter().map(|(_, rows)| rows.len()).sum();
        return col()
            .key("settings-results")
            .w_full()
            .gap(t.space.s2)
            .child(result_summary(count, groups.len(), t))
            .child(body);
    }
    body
}

fn category_list(
    desk: &Desk,
    t: &Tokens,
    searching: bool,
    groups: &[(Category, Vec<entries::Entry>)],
) -> El {
    let s = &t.space;
    let mut body = col().w_full().gap(if t.touch() { s.s4 } else { s.section });
    // At accessibility sizes the keyboard and editor can leave only one
    // line for results. Put the first setting there when it's the only group.
    let show_group = !searching || !large_phone_text(t) || groups.len() > 1;
    for (category, entries) in groups {
        let section = category_heading(*category, desk, t, searching, show_group)
            .key(format!("section-{}", category.key()));
        body = body.child(section.child(setting_rows(entries, desk, t, searching)));
        if *category == Category::Appearance && !searching {
            body = body.child(controls::preview(desk, t));
        }
    }
    body
}

fn category_heading(
    category: Category,
    desk: &Desk,
    t: &Tokens,
    searching: bool,
    show_group: bool,
) -> El {
    let s = &t.space;
    let in_header = !searching && t.touch() && desk.settings_ui.category == Some(category);
    let level = if t.touch() {
        Level::Section
    } else {
        Level::Card
    };
    col()
        .w_full()
        .gap(if t.touch() { s.s1 } else { s.s2 })
        .children((show_group && !in_header).then(|| heading(level, category.name(), t.touch(), t).wrap().px(s.s4)))
        .children((!t.touch() && category == Category::Keyboard && !searching).then(|| {
            text("Select a shortcut and press the new keys. Escape cancels. Backspace removes the shortcut.")
                .key("settings-keyboard-help")
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
                .wrap()
                .px(s.s4)
        }))
}

/// A search that found nothing, and what to try instead.
fn no_results(t: &Tokens) -> El {
    empty_state(
        Some(&icons::SEARCH),
        "No matching settings",
        Some("Try a setting name or value, such as “theme” or “100%”.".to_owned()),
        &form_type(t.touch(), t),
        t,
    )
    .key("settings-no-results")
}

/// Every phone page's header ([`super::phone::navigation::page_header`]):
/// Back leads only where there is a level to go back to, the title starts
/// beside it, and Close stands where the terminal's ⋯ did. A swipe in from
/// the left edge goes back, or at the top level closes.
fn phone_heading(desk: &Desk, t: &Tokens) -> El {
    let category = desk.settings_ui.category;
    let close = close_button(desk, "settings-close", "Close", t)
        .focusable(true)
        .on_press(Desk::close_settings);
    let back = category.map(|_| {
        inline_button(
            desk,
            "settings-back",
            "Back to Settings",
            &icons::CHEVRON_LEFT,
            true,
            t,
        )
        .focusable(true)
        .on_press(Desk::settings_back)
    });
    // The title fades through as a level goes in or out, the one leaving
    // gone before the next shows, as a navigation bar's. Every sheet's
    // title type, capped as theirs is, so at the largest text sizes the
    // close keeps its place.
    let title = heading(
        Level::Title,
        category.map_or("Settings", Category::name),
        true,
        t,
    )
    .key(format!(
        "settings-title-{}",
        category.map_or("settings", Category::name)
    ))
    .transition(super::motion::swap(t.motion.select, t))
    .truncate();
    page_header(back, title, close, t)
}

/// A quieter top edge below the heading, and a stronger cue toward more
/// content below. Keyboard-revealed controls stop clear of either fade.
fn overflow_fade(t: &Tokens) -> rune::ScrollFade {
    rune::ScrollFade::strength(t.space.s4).with_end(rune::ScrollFade::strength(t.space.s6).linear())
}

/// The scroller: each category's is its own, keyed apart, so a category
/// opens at its top. On a desktop a switch is a short fade through, the
/// last gone before the next shows (`motion::swap`); on a
/// phone the list comes back where it was left, and a level going in
/// slides over the one it leaves.
fn scroller(desk: &Desk, t: &Tokens) -> El {
    let content = content(desk, t).key(desk.settings_scroller());
    if desk.phone.is_none() {
        return content.transition(super::motion::swap(t.motion.select, t));
    }
    let deeper = desk.settings_ui.category.is_some();
    let content = content.transition(super::phone::motion::level(deeper, t));
    if deeper {
        // A level is a page of its own: opaque, and over the list it
        // covers as it comes in and as it goes back out. A swipe from the
        // leading edge slides it, not the whole page, off the list.
        let level = content.fill(t.roles.layer.raised.paint()).paint_order(1);
        return settings_level(desk, level, t);
    }
    content
        .on_scroll_offset(desk.settings_ui.list_scroll.follow())
        .on_layout_tx(|d: &mut Desk, _, tx| d.restore_settings_list(tx))
}

fn content(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    // Match the palette: replace results as the user types, keeping category
    // transitions on the enclosing scroller and warnings outside the list.
    let results = col().w_full().child(detail(desk, t));
    let results = if desk.settings_search_focused() || query_active(desk) {
        super::motion::typed(results)
    } else {
        results
    };
    let body = col()
        .w_full()
        .padding(s.s4)
        .gap(s.s4)
        .frame_motion(rune::Anim::INSTANT)
        // A search must never conceal an update failure or protocol warning.
        .children(updates::warnings(desk, t))
        .child(results);
    let body = if t.touch() {
        body.max_w(phux_design::tokens::LAYOUT.content_max.phone_column)
            .self_center()
            .pt(s.s2)
    } else {
        body
    };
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
        .child(body)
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
    let column = phux_design::tokens::LAYOUT.content_max.phone_column;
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
        // Its modal is the frame it stands in (`phone::frames::settings_frame`),
        // which also owns the dock its search is typed with. It arrives as
        // nothing, leaving the entrance to the page.
        .transition(rune::Transition::none())
        .child(super::phone::settings_page(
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
                .child(phone_heading(desk, t).max_w(column).self_center())
                // Search under the header, as a system list's is: where
                // the eye starts, the results filling in beneath it.
                .child(
                    el().w_full()
                        .max_w(column)
                        .self_center()
                        .px(t.space.s4)
                        .pb(t.space.s1)
                        .child(search(desk, t)),
                )
                .child(scroller(desk, t)),
            t,
        ))
}

/// The desktop's category rail: grouped with a wider break between the
/// three parts, scrolling on its own so every destination stays reachable.
fn rail(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    col()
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
        .children(
            CATEGORY_GROUPS
                .into_iter()
                .enumerate()
                .flat_map(move |(group, categories)| {
                    categories.iter().enumerate().map(move |(index, category)| {
                        let item = category_row(*category, desk, t, false);
                        if group > 0 && index == 0 {
                            item.mt(s.s3)
                        } else {
                            item
                        }
                    })
                }),
        )
}

/// The desktop's sheet: the category rail beside the detail, which
/// scroll apart, at a fixed height so a category never resizes it.
fn desktop(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let detail = col()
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
        .child(scroller(desk, t));
    // Clearing a search moves its results, so the dismissal needs the Tx.
    Sheet::new(
        "settings",
        "Settings",
        SheetWidth::Wide,
        Desk::close_settings,
    )
    .fill(t.roles.layer.sidebar.paint())
    .fixed(GEOMETRY.sheet_h)
    .escape(Desk::settings_escape)
    .build(desk, row().child(rail(desk, t)).child(detail), t)
}

pub(super) fn view(desk: &Desk, p: &Tokens) -> El {
    let t = p;
    match desk.phone {
        Some(_) => phone(desk, t),
        None => desktop(desk, t),
    }
}

#[cfg(test)]
#[path = "settings/tests/navigation_polish.rs"]
mod navigation_polish;
#[cfg(test)]
mod tests;
