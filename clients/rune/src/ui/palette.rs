//! The command palette: a field over ranked rows in sections, on one
//! column grid; and the context menu, the kit's.
//!
//! On a desktop it floats as a glass panel under the window's top. On a
//! phone it is a page, as the Sessions page is: a search field with
//! Cancel over grouped cards, filling the room above the keyboard.

use crate::ui::controls::{Edging, Ground, Surface};
use std::ops::Range;

use crate::ui::tokens::Voice;
use rune::{El, col, el, row, text};

use super::overlay::{EXTENTS, Glass};
use super::state_marks::attention_count;
use super::tokens::{Paint, Tier, Tokens, Type};
use super::{Rule, element_keys, empty_state, footer_hints, icons};
use crate::desk::Desk;
use crate::palette::{Hit, Mode};
use crate::ui::Cover;

mod header;
mod marks;
pub(in crate::ui) use marks::action_mark;
mod menu;
mod page;
mod rows;
use header::{desktop_header, verb_and_glyph};
pub(super) use menu::context_menu;
#[cfg(test)]
use rows::details_keys;
use rows::{Rows, detail_max};

/// The palette's one column grid. Every leading edge (the field's glyph,
/// the rows' marks, the section headings, the footer's keys) sits
/// [`Grid::lead`] in from the panel or page; every text (the query, the
/// rows' titles) at [`Grid::text`].
#[derive(Clone, Copy)]
pub(super) struct Grid {
    /// The list's inset: from the panel on a desktop, from the page's edge
    /// to a card's rows on a phone.
    pub inset: f32,
    /// A row's own padding before its mark.
    pub pad: f32,
    /// The marks' column.
    pub slot: f32,
    /// Between a mark and its title.
    pub gap: f32,
    pub row_h: f32,
    /// The form's type roles: a phone's are its own.
    pub ty: Type,
    pub phone: bool,
}

impl Grid {
    fn new(t: &Tokens, phone: bool) -> Self {
        let s = &t.space;
        // The rows' own padding and gaps are the list rhythm's: the grid
        // only adds the marks' column and the list's inset.
        let m = super::Rhythm::grouped(phone).metrics(t);
        if phone {
            Self {
                // A card's rows run to its edges, as an iOS grouped list's
                // cells do: the row pads its mark in.
                inset: super::tokens::phone::page_margin(),
                pad: m.pl,
                // The Sessions page's leading column: its step up to the
                // grid's text cap, then as wide as the grown mark and a step.
                slot: ((s.s5 + s.s1) * t.type_scale.min(crate::desk::accessibility::GRID_CAP))
                    .max(t.icon.size.md + s.s1),
                gap: m.gap,
                row_h: m.min_h,
                ty: t.phone,
                phone,
            }
        } else {
            Self {
                inset: s.s2,
                pad: m.pl,
                slot: s.s6,
                gap: m.gap,
                row_h: m.min_h,
                ty: t.phone,
                phone,
            }
        }
    }

    /// The marks' column, from the panel's (or page's) edge.
    pub(super) fn lead(&self) -> f32 {
        self.inset + self.pad
    }

    /// The titles' column, from the panel's (or page's) edge.
    pub(super) fn text(&self) -> f32 {
        self.lead() + self.slot + self.gap
    }

    /// Where the list's rows are inset from: the panel on a desktop, the
    /// page's margin on a phone.
    const fn list_edge(&self) -> f32 {
        if self.phone {
            super::tokens::phone::page_margin()
        } else {
            self.inset
        }
    }

    /// The marks' column cell for `mark`: a square centred on the title's
    /// line on a desktop; on a phone at the column's leading edge, as the
    /// Sessions page sets its marks.
    pub(super) fn mark_cell(&self, key: String, mark: El) -> El {
        if self.phone {
            row().key(key).w(self.slot).items_center().child(mark)
        } else {
            el().key(key)
                .size(self.slot, self.slot)
                .center()
                .child(mark)
        }
    }

    /// A row's corners, nested in what holds it by the list's inset. A
    /// phone's rows are square: their card's corners clip them.
    pub(super) fn row_radius(&self, t: &Tokens) -> f32 {
        if self.phone {
            0.0
        } else {
            t.nested(t.radius.lg, self.inset)
        }
    }
}

/// A section's heading on the marks' column, never a row the arrows land
/// on. These are quiet captions, subordinate to the results on either form.
/// Needs you counts its rows in its tone, with its mark, as Sessions does.
fn heading(title: &'static str, rows: Range<usize>, g: &Grid, t: &Tokens) -> El {
    let s = &t.space;
    let at = rows.start;
    let count = (title == crate::palette::sections::NEEDS_YOU).then(|| rows.len());
    let label = count.map_or_else(|| title.to_owned(), |n| format!("{title}, {n}"));
    let name = text(title)
        .font(g.ty.caption.medium())
        .color(t.roles.text.dim.paint())
        .grow(1.0)
        .min_w(0.0);
    // Whole, wrapped, at the accessibility sizes, as the Sessions page
    // sets a section's name; one line otherwise.
    let name = if g.phone && t.large_text() {
        name.wrap()
    } else {
        name.truncate()
    };
    row()
        .key(element_keys::palette_section(at))
        .w_full()
        .pl(g.pad)
        .pr(g.pad)
        .pt(heading_top(at, g, t))
        .pb(s.s1)
        .gap(s.s2)
        .items_center()
        .role("heading")
        .label(label)
        .child(name.a11y_hidden())
        .children(count.map(|n| {
            attention_count(n, &g.ty, t)
                .key("palette-needs-you-count")
                .a11y_hidden()
        }))
}

/// The phone's grouped cards and search bar, as the Sessions page fills
/// its own: one step up from the page, so a card reads as a card on dark
/// as it does on light.
pub(super) fn card_fill(t: &Tokens) -> rune::Color {
    if t.dark() {
        t.roles.layer.overlay.paint()
    } else {
        t.roles.layer.raised.paint()
    }
}

/// The list's runs: each heading's title and the rows under it, or one
/// untitled run when the list has no sections.
fn runs(
    headings: &[(usize, &'static str)],
    len: usize,
) -> Vec<(Option<&'static str>, Range<usize>)> {
    if headings.is_empty() {
        return vec![(None, 0..len)];
    }
    let ends = headings.iter().skip(1).map(|(at, _)| *at).chain([len]);
    headings
        .iter()
        .zip(ends)
        .map(|(&(at, title), end)| (Some(title), at..end))
        .collect()
}

/// A phone's run of rows: one grouped card, a hairline between rows from
/// the titles' column to the card's trailing edge, as an iOS grouped
/// list's separators run. A picked row fills to the card's edges, its
/// corners the card's.
fn card(rows: &Rows<'_>, hits: &[Hit], range: Range<usize>) -> El {
    let t = rows.t;
    let g = &rows.grid;
    let mut card = col()
        .w_full()
        .radius(t.radius.xl)
        .continuous_corners()
        .clip_rounded(t.radius.xl)
        .fill(card_fill(t));
    let first = range.start;
    for index in range {
        if index > first {
            card = card.child(Rule::Muted.from(g.pad + g.slot + g.gap, t));
        }
        card = card.child(rows.row(&hits[index], index));
    }
    card
}

/// The ranked rows in their sections: flat under headings on a desktop,
/// a card per section on a phone.
fn list(rows: &Rows<'_>, hits: &[Hit], headings: &[(usize, &'static str)]) -> El {
    let t = rows.t;
    let g = &rows.grid;
    // Rows land at once as the query changes them, however fast it is
    // typed; only the panel's height and the selection move.
    let mut results = super::motion::typed(
        col()
            .key("palette-results")
            .role("listbox")
            .label("Results")
            .focus_group(),
    )
    .w_full();
    results = if g.phone {
        let margin = super::tokens::phone::page_margin();
        // An unsectioned list (Themes) keeps a heading's room above it.
        let top = if headings.is_empty() { t.space.s4 } else { 0.0 };
        // Headings carry their own spacing; do not add it twice between
        // every heading and card in a short keyboard viewport.
        results.px(margin).pt(top).pb(t.space.s4)
    } else {
        results.padding(g.inset)
    };
    for (title, range) in runs(headings, hits.len()) {
        if let Some(title) = title {
            results = results.child(heading(title, range.clone(), g, t));
        }
        if g.phone {
            results = results.child(card(rows, hits, range));
        } else {
            for index in range {
                results = results.child(rows.row(&hits[index], index));
            }
        }
    }
    results
}

/// What stands in the list when it has no rows, or a note under them.
fn notes(desk: &Desk, results: El, hits: &[Hit], g: &Grid, t: &Tokens) -> El {
    let search = desk.connection.paths.as_ref();
    let query = desk.palette_query.text.trim();
    if hits.is_empty() && search.is_none() && !query.is_empty() {
        return results.child(no_results(query, desk.palette_mode, g, t));
    }
    if hits.is_empty() {
        let empty = match search {
            Some(s) if s.says_searching() => "Searching…",
            // A fast answer lands without a note flashing before it.
            Some(s) if s.searching() => return results,
            Some(s) if s.note.is_some() => s.note.as_deref().unwrap_or_default(),
            _ if desk.palette_mode == Mode::Screens => {
                desk.connection.resources.screens.empty_text()
            }
            _ if desk.palette_mode == Mode::SplitHosts => {
                "No other host is reachable. Add one in Settings → Remote hosts."
            }
            _ if desk.palette_mode == Mode::Popup => "Type the shell command to run in a popup.",
            _ => "Nothing matches",
        };
        return results.child(empty_state(None, empty, None, &g.ty, t));
    }
    match search.and_then(|s| s.note.clone()) {
        Some(note) => results.child(
            el().w_full()
                .pl(g.text() - g.list_edge())
                .pr(g.pad)
                .py(t.space.s1)
                .child(
                    text(note)
                        .font(g.ty.caption)
                        .color(t.roles.text.dim.paint()),
                ),
        ),
        None => results,
    }
}

fn rows<'a>(
    desk: &'a Desk,
    t: &'a Tokens,
    g: &Grid,
    hits: &[Hit],
    bare_themes: bool,
    detail_max: f32,
) -> Rows<'a> {
    let current_terminal = desk.shown_resource().cloned();
    Rows {
        desk,
        t,
        grid: *g,
        picked: desk.palette_picked.min(hits.len().saturating_sub(1)),
        show_pick: desk.palette_pick_shown(),
        ground: if g.phone {
            card_fill(t)
        } else {
            t.roles.layer.overlay.paint()
        },
        bare_themes,
        detail_max,
        shown: desk.addressable(),
        current_terminal,
        current_session: desk.selected_session_name(),
        kept_theme: desk.kept_theme().map(|theme| theme.id),
        checks: hits.iter().any(|hit| rows::can_be_current(&hit.item)),
    }
}

/// The list that scrolls: up to its cap on a desktop, the page's height
/// on a phone. A row cut by the edge fades rather than slicing mid-glyph,
/// and says more lies below.
fn scroller(content: El, g: &Grid, cap: f32, t: &Tokens) -> El {
    let list = col()
        .key("palette-scroll")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .child(content);
    if g.phone {
        list.grow(1.0)
            .scroll_edge_fade(t.space.s4)
            .scroll_margin(t.space.s4)
    } else {
        // The fade spans the half row the cap leaves, so it reads as a
        // row going on, not a smudge.
        list.max_h(cap).scroll_edge_fade(t.space.s4)
    }
}

/// The desktop list's height: `base`, moved up to the middle of the row
/// it would end in, so half a row always says more lies below, whatever
/// the headings above it took.
fn half_row_cap(
    base: f32,
    hits: &[Hit],
    headings: &[(usize, &'static str)],
    g: &Grid,
    t: &Tokens,
) -> f32 {
    let s = &t.space;
    let row_h = g.row_h.max(g.ty.body.line_px() + 2.0 * s.s1);
    let mut y = g.inset;
    let mut last_mid = None;
    for (title, range) in runs(headings, hits.len()) {
        if title.is_some() {
            y += heading_top(range.start, g, t) + g.ty.caption.line_px() + s.s1;
        }
        for _ in range {
            let mid = y + row_h / 2.0;
            if y + row_h > base {
                // A heading the cut would split gives way to the row above.
                return if mid <= base {
                    mid
                } else {
                    last_mid.unwrap_or(base)
                };
            }
            last_mid = Some(mid);
            y += row_h;
        }
    }
    base
}

/// The room over a section's heading: less over the list's first.
const fn heading_top(at: usize, g: &Grid, t: &Tokens) -> f32 {
    if g.phone {
        return if at == 0 { t.space.s1 } else { t.space.s2 };
    }
    if at > 0 { t.space.s3 } else { t.space.s1 }
}

/// `top` is the room above the panel (a phone's top inset); a short window
/// scrolls its rows.
pub(super) fn view(desk: &Desk, p: &Tokens, top: f32) -> El {
    let t = p;
    let s = &t.space;
    let r = &t.roles;
    let phone = desk.phone.is_some();
    let mode = desk.palette_mode;
    let g = Grid::new(t, phone);
    let hits = desk.palette_hits();
    // Counted before the list is cut to its rows. What a search that
    // found nothing offers to create are no results.
    let offers = |hit: &Hit| {
        crate::palette::sections::section(&hit.item) == crate::palette::sections::CREATE
    };
    let found = if mode == Mode::All && hits.iter().all(offers) {
        0
    } else {
        hits.len()
    };
    let hits = &hits[..hits.len().min(crate::palette::ROWS)];
    let headings = desk.palette_headings(hits);
    let bare = mode == Mode::Themes || !headings.is_empty();
    let (width, rows_h) = if mode == Mode::Paths {
        (EXTENTS.paths_w, EXTENTS.paths_rows_h)
    } else {
        (EXTENTS.palette_w, EXTENTS.palette_rows_h)
    };
    let rows = rows(desk, t, &g, hits, bare, detail_max(desk, width, t));
    let results = notes(desk, list(&rows, hits, &headings), hits, &g, t);
    let cap = half_row_cap(rows_h, hits, &headings, &g, t);
    if phone {
        return page::view(desk, t, &g, scroller(results, &g, cap, t), top);
    }
    let scrim = el()
        .key("palette-scrim")
        .cover()
        .on_layout(|d: &mut Desk, rect| d.pointer.window = [rect[2], rect[3]])
        .modal(true, |d: &mut Desk| d.close_palette());
    let scrim = super::motion::at_once(scrim);
    let (verb, _) = verb_and_glyph(mode);
    let panel = col()
        .key("palette")
        // A narrow window takes what it has.
        .w_full()
        .max_w(width)
        .shrink()
        .min_h(0.0)
        .radius(t.radius.lg)
        .clip_rounded(t.radius.lg)
        // Its height eases to what the results take (the query's commits
        // animate on a desktop, `header::field`), the footer with it.
        .token_motion(t.motion.select.enter)
        .child(super::motion::typed(desktop_header(desk, t, &g, found)))
        .child(Rule::Muted.inset(g.lead(), t).key("palette-header-rule"))
        .child(scroller(results, &g, cap, t))
        .child(Rule::Muted.inset(g.lead(), t).key("palette-footer-rule"))
        // The hints follow the query: Enter's verb goes with the last row.
        .child(super::motion::typed(
            el().key("palette-footer")
                .w_full()
                .px(g.lead())
                .py(s.s2)
                .child(footer_hints(&hints(!hits.is_empty(), verb), t)),
        ));
    let panel = Surface::new(Tier::Overlay)
        .ground(Ground::Glass(Glass::Overlay, r.layer.overlay))
        .edge(Edging::Sheen)
        .dress(panel, t);
    // Paths open where they'll land.
    if mode == Mode::Paths
        && let Some([x, y]) = desk.cursor_point()
    {
        return scrim.child(at_cursor(desk, panel, x, y, t));
    }
    scrim.child(glance_wash(t)).child(
        col()
            .w_full()
            .h_full()
            .pt(desktop_top(desk))
            .px(s.s3)
            .pb(s.s3)
            .items_center()
            .child(panel),
    )
}

/// The palette is a glance, not a sheet: the window stays in sight under
/// it, behind a third of the modal scrim (`layer.scrim`, which the
/// blocking sheets keep), fading in on the fade curve as the panel pops.
fn glance_wash(t: &Tokens) -> El {
    let scrim = t.roles.layer.scrim.paint();
    el().key("palette-wash")
        .cover()
        .fill(t.alpha(scrim, scrim.a / 3.0))
        .inert()
        .transition(super::motion::fade(t))
}

/// The keys the foot teaches: with nothing to move to or open, only
/// Escape does anything.
fn hints(rows: bool, verb: &'static str) -> Vec<(&'static str, &'static str)> {
    let moves = [("↑↓", "move"), ("↩", verb)];
    let moves = if rows { &moves[..] } else { &[] };
    moves.iter().copied().chain([("esc", "close")]).collect()
}

/// The room above the desktop panel: its usual drop, or a share of a short
/// window, as Spotlight sits a fifth of the way down.
fn desktop_top(desk: &Desk) -> f32 {
    let [_, window_h] = desk.pointer.window;
    let top = EXTENTS.palette_top;
    if window_h <= 0.0 {
        return top;
    }
    top.min(window_h * EXTENTS.palette_top_share)
        .max(EXTENTS.palette_top_min)
}

/// The path picker under the cursor's line, or above it where there is no
/// room below.
fn at_cursor(desk: &Desk, panel: El, x: f32, y: f32, t: &Tokens) -> El {
    let [window_w, window_h] = desk.pointer.window;
    let gap = t.space.s1;
    let below = y + gap;
    let tall = EXTENTS.paths_h;
    let y = if window_h > 0.0 && below + tall > window_h {
        (y - desk.metrics().cell_h - tall - gap).max(0.0)
    } else {
        below
    };
    panel.absolute(fit(x, EXTENTS.paths_w, window_w, gap), y)
}

/// What a mode lists, for the hint under a search that found nothing.
const fn try_hint(mode: Mode) -> &'static str {
    match mode {
        Mode::All => "Try a command, session or pane name.",
        Mode::Sessions => "Type a new session name or search for a conversation.",
        Mode::Themes => "Try a theme name.",
        Mode::Shortcuts | Mode::Essentials => "Try a command name or a key.",
        Mode::Paths => "Try another file or folder name.",
        Mode::Screens => "Try a display or window name.",
        Mode::SplitHosts => "Try a host name, Right or Down.",
        Mode::Mirror(_) => "Try a pane name.",
        Mode::Popup => "Try a command to run.",
    }
}

/// A search that found nothing: what was looked for, quoted, and what the
/// list holds, so the next try is a better one.
fn no_results(query: &str, mode: Mode, g: &Grid, t: &Tokens) -> El {
    let detail = format!(
        "Nothing matches \u{201c}{query}\u{201d}. {}",
        try_hint(mode)
    );
    empty_state(Some(&icons::SEARCH), "No results", Some(detail), &g.ty, t)
        .key("palette-no-results")
}

/// `at` moved back so `size` fits in `window`, `gap` from its edge. A
/// window not measured yet (zero) leaves it where the press was.
fn fit(at: f32, size: f32, window: f32, gap: f32) -> f32 {
    if window <= 0.0 {
        return at;
    }
    at.min(window - size - gap).max(0.0)
}

#[cfg(test)]
mod motion_tests;
#[cfg(test)]
mod tests;
