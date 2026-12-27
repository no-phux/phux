//! The palette's field row: the mode's glyph on the marks' column, the
//! query on the titles'; quiet scope and count at the trailing edge on a
//! desktop, Cancel beside the search field on a phone.

use crate::ui::Pressable;
use rune::{El, row, text, text_input};

use super::super::icons;
use super::super::tokens::{Paint, Tokens, Type};
use super::Rows;
use crate::desk::Desk;
use crate::palette::Mode;

/// What the field says it searches, by mode.
const fn prompt(mode: Mode) -> &'static str {
    match mode {
        Mode::All => "Search",
        Mode::Mirror(source) => source.prompt(),
        Mode::Tabs => "Find a tab by name or number…",
        Mode::Sessions => "Find a session or conversation…",
        Mode::Themes => "Preview a theme…",
        Mode::Paths => "Find a file or folder…",
        Mode::Screens => "Filter displays and windows…",
        Mode::SplitHosts => "Find a host or split direction…",
    }
}

fn field(rows: &Rows<'_>, font: rune::TextStyle) -> El {
    let desk = rows.desk;
    let r = &rows.t.roles;
    // The field keeps the keys while ↑/↓ move the pick: naming the picked
    // row as its active descendant lets a screen reader say each one.
    let picked = rows.picked.map(crate::ui::element_keys::palette_row);
    let placeholder = r.text.faint;
    text_input(&desk.palette_query, font)
        .key("palette-query")
        .label("Command search")
        .controls("palette-results")
        .active_descendant(picked.unwrap_or_default())
        // The modal opens on its field, ahead of the list's picked row.
        .autofocus()
        .single_line()
        .grow(1.0)
        // A narrow window truncates the hint rather than overflowing.
        .min_w(0.0)
        .color(r.text.text.paint())
        .placeholder(
            prompt(desk.palette_mode),
            placeholder.paint(),
        )
        .on_edit(|d: &mut Desk| &mut d.palette_query)
        .on_input_key(|d: &mut Desk, event, tx| d.palette_key(event, tx))
        .on_input_change(|d: &mut Desk, _| {
            d.palette_edited();
        })
        .on_submit(|d: &mut Desk, tx| d.palette_run(None, tx))
}

/// The search bar's type: the phone's bar roles ([`Tokens::bar`]), so the
/// field keeps room for its hint beside Cancel at the largest text.
const fn bar_type(t: &Tokens) -> Type {
    t.bar
}

const fn bar_scale(t: &Tokens) -> f32 {
    t.type_scale.min(crate::desk::accessibility::GRID_CAP)
}

/// The phone's search bar, as the Sessions page draws its own: the
/// magnifier in the marks' column and the query on the titles', with
/// Cancel beside it.
pub(super) fn phone_header(rows: &Rows<'_>) -> El {
    let (t, g) = (rows.t, &rows.grid);
    let s = &t.space;
    let margin = crate::ui::tokens::phone::page_margin();
    let dim = t.roles.text.dim.paint();
    // The lead role: an iOS field under 16 points zooms the page. Its line
    // sits on the magnifier's centre, with at least a step above and below
    // it at every text size.
    let font = bar_type(t).lead;
    let line = font.line_px();
    let search = row()
        .key("palette-search")
        .grow(1.0)
        .min_w(0.0)
        .pl(g.lead() - margin)
        .pr(s.s2)
        .gap(g.gap)
        .items_center()
        // The Sessions page's search capsule: a fill alone reads as a
        // field, as a system search field does.
        .radius(t.radius.full)
        .continuous_corners()
        .fill(super::card_fill(t))
        .child(
            g.mark_cell(
                "palette-glyph".to_owned(),
                rune::icon(&icons::SEARCH, t.icon.grid * bar_scale(t))
                    .color(dim)
                    .a11y_hidden(),
            ),
        )
        // The hint says what is searched without taking the field's room
        // for a separate scope label at large text sizes.
        .child(crate::ui::centred_line(
            field(rows, font),
            font,
            s.touch_min.max(line + 2.0 * s.s2),
        ));
    // Increased contrast keeps the field's edge.
    let search = if t.increased_contrast {
        search.border(s.hairline, t.roles.border.control.paint())
    } else {
        t.well(search)
    };
    let cancel = row()
        .key("palette-cancel")
        .role("button")
        .label("Cancel")
        .min_h(s.touch_min)
        .min_w(s.touch_min)
        .px(s.s1)
        .center()
        .pressable(t)
        // A press leaves the field its keyboard until the page closes;
        // Escape is Cancel's key.
        .preserve_focus_on_press(true)
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| {
            d.close_palette();
            tx.blur();
        })
        .child(
            text("Cancel")
                .font(bar_type(t).body)
                .color(t.roles.accent.accent_text.paint())
                .a11y_hidden(),
        );
    row()
        .key("palette-header")
        .w_full()
        .px(margin)
        .py(s.s2)
        .gap(s.s2)
        .items_center()
        .child(search)
        .child(cancel)
}
