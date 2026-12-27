//! The palette's field row: the mode's glyph on the marks' column, the
//! query on the titles'; quiet scope and count at the trailing edge on a
//! desktop, Cancel beside the search field on a phone.

use crate::ui::Pressable;
use crate::ui::tokens::Voice;
use rune::{El, el, row, text, text_input};

use super::super::icons;
use super::super::overlay::EXTENTS;
use super::super::tokens::{Paint, Tokens, Type};
use super::{Grid, Rows};
use crate::desk::Desk;
use crate::palette::Mode;

/// What the field says it searches, by mode.
const fn prompt(mode: Mode, phone: bool) -> &'static str {
    match mode {
        Mode::All if phone => "Search",
        Mode::All => "Jump to a pane, session, or action…",
        Mode::Mirror(source) => source.prompt(),
        Mode::Shortcuts => "Filter keyboard shortcuts…",
        Mode::Essentials => "The keys worth learning first; pick one to try it…",
        Mode::Tabs => "Find a tab by name or number…",
        Mode::Sessions => "Find a session or conversation…",
        Mode::SidebarViews => "Choose a sidebar view…",
        Mode::Themes => "Preview a theme…",
        Mode::Paths => "Find a file or folder…",
        Mode::Screens => "Filter displays and windows…",
        Mode::SplitHosts => "Find a host or split direction…",
        Mode::Popup => "Enter a shell command…",
    }
}

/// A sub-mode's name, shown beside the query on desktop.
const fn mode_name(mode: Mode) -> Option<&'static str> {
    Some(match mode {
        Mode::All => return None,
        Mode::Mirror(_) => "Mirror",
        Mode::Shortcuts => "Shortcuts",
        Mode::Essentials => "Essentials",
        Mode::Tabs => "Tabs",
        Mode::Sessions => "Sessions",
        Mode::SidebarViews => "Sidebar views",
        Mode::Themes => "Themes",
        Mode::Paths => "Paths",
        Mode::Screens => "Screens",
        Mode::SplitHosts => "Split Hosts",
        Mode::Popup => "Popup",
    })
}

fn glyph(mode: Mode) -> &'static rune::Icon {
    match mode {
        Mode::Paths => &icons::FOLDER,
        Mode::Themes => &icons::PALETTE,
        Mode::Sessions | Mode::Tabs => &icons::WINDOW,
        Mode::SidebarViews => &icons::SIDEBAR,
        Mode::SplitHosts => &icons::MACHINES,
        Mode::Popup => &icons::BOLT,
        _ => &icons::SEARCH,
    }
}

fn field(rows: &Rows<'_>, font: rune::TextStyle) -> El {
    let desk = rows.desk;
    let r = &rows.t.roles;
    // The field keeps the keys while ↑/↓ move the pick: naming the picked
    // row as its active descendant lets a screen reader say each one.
    let picked = rows.picked.map(crate::ui::element_keys::palette_row);
    let placeholder = if rows.grid.phone {
        r.text.faint
    } else {
        r.text.dim
    };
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
            prompt(desk.palette_mode, rows.grid.phone),
            placeholder.paint(),
        )
        .on_edit(|d: &mut Desk| &mut d.palette_query)
        .on_input_key(|d: &mut Desk, event, tx| d.palette_key(event, tx))
        .on_input_change(|d: &mut Desk, tx| {
            d.palette_edited();
            // A desktop panel eases to the rows a query leaves, where
            // typing would land it; the rows themselves still land at once.
            if d.phone.is_none() {
                tx.animated();
            }
        })
        .on_submit(|d: &mut Desk, tx| d.palette_run(None, tx))
}

/// The quiet metadata trailing the query: the sub-mode's name and the
/// result count, one cluster with a faint dot between them. The scope is
/// context, so it stays regular weight; the count carries tabular figures
/// and is the one piece that changes as the query does.
fn desktop_meta(scope: Option<&str>, count: Option<usize>, g: &Grid, t: &Tokens) -> Option<El> {
    if scope.is_none() && count.is_none() {
        return None;
    }
    let r = &t.roles;
    let mut cluster = row().items_center().gap(t.space.s2).shrink();
    let has_scope = scope.is_some();
    cluster = cluster.children(scope.map(|name| {
        text(name.to_owned())
            .key("palette-mode")
            .a11y_hidden()
            .font(g.ty.caption)
            .color(r.text.dim.paint())
    }));
    if has_scope && count.is_some() {
        cluster = cluster.child(
            text("·")
                .a11y_hidden()
                .font(g.ty.caption)
                .color(r.text.faint.paint()),
        );
    }
    Some(cluster.children(count.map(|n| {
        let counted = match n {
            1 => "1 result".to_owned(),
            n => format!("{n} results"),
        };
        text(counted)
            .key("palette-count")
            .font(g.ty.caption.figures())
            .color(r.text.dim.paint())
    })))
}

/// The desktop's field row: the mode's glyph in the marks' column, the
/// query on the titles', scope and result count at the trailing edge.
pub(super) fn desktop_header(
    rows: &Rows<'_>,
    count: usize,
    verb: Option<&str>,
    multiple: bool,
) -> El {
    let (desk, t, g) = (rows.desk, rows.t, &rows.grid);
    let s = &t.space;
    let r = &t.roles;
    let inset = g.inset;
    let instructions = match verb {
        Some(what) if multiple => {
            format!("Up and Down to move. Return to {what}. Escape to close.")
        }
        Some(what) => format!("Return to {what}. Escape to close."),
        None => "Escape to close.".to_owned(),
    };
    let query = field(rows, g.ty.lead).description(instructions);
    let scope = mode_name(desk.palette_mode);
    let query = match scope {
        Some(_) if desk.palette_mode == Mode::Popup => query.label("Popup command"),
        Some(name) => query.label(format!("{name} search")),
        None => query,
    };
    let typed = !desk.palette_query.text.trim().is_empty();
    let glyph_ink = if typed {
        r.accent.accent_text
    } else {
        r.text.dim
    };
    let result_count = (typed && count > 0 && desk.palette_mode != Mode::Popup).then_some(count);
    let search = row()
        .key("palette-search")
        .w_full()
        .min_h(EXTENTS.palette_header_h - 2.0 * inset)
        .pl(g.pad)
        .pr(g.end_pad)
        .gap(g.gap)
        .items_center()
        .radius(g.row_radius(t))
        .fill(r.layer.ground.paint())
        .focus_visible_within_ring(s.hairline, -s.hairline, r.border.focus.paint())
        .child(
            g.mark_cell(
                "palette-glyph".to_owned(),
                rune::icon(glyph(desk.palette_mode), t.icon.size.md)
                    .color(glyph_ink.paint())
                    .a11y_hidden(),
            ),
        )
        .child(query)
        .children(desktop_meta(scope, result_count, g, t));
    let search = if t.increased_contrast {
        search.border(s.hairline, r.border.control.paint())
    } else {
        t.well(search)
    };
    el().key("palette-header")
        .w_full()
        .px(inset)
        .pt(inset)
        .pb(inset)
        .child(search)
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
