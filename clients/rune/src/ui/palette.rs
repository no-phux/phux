//! The command palette: a field over ranked rows in sections, on one
//! column grid; and the context menu, the kit's.
//!
//! On a desktop it floats as a glass panel under the window's top. On a
//! phone it is a page, as the Sessions page is: a search field with
//! Cancel over grouped cards, filling the room above the keyboard.

use std::ops::Range;

use crate::ui::tokens::Voice;
use rune::{El, col, el, row, text};

use super::state_marks::attention_count;
use super::tokens::{Paint, Tokens, Type};
use super::{Rule, element_keys, empty_state, icons};
use crate::desk::Desk;
use crate::palette::{Hit, Mode};

mod header;
mod marks;
pub(in crate::ui) use marks::action_mark;
mod menu;
mod page;
mod rows;
pub(super) use menu::context_menu;
use rows::Rows;
#[cfg(test)]
use rows::details_keys;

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
    /// Space after the last accessory, shared with the search and footer.
    pub end_pad: f32,
    /// The marks' column.
    pub slot: f32,
    /// Between a mark and its title.
    pub gap: f32,
    /// The form's type roles: a phone's are its own.
    pub ty: Type,
}

impl Grid {
    fn new(t: &Tokens) -> Self {
        let s = &t.space;
        // The rows' own padding and gaps are the list rhythm's: the grid
        // only adds the marks' column and the list's inset.
        let m = super::Rhythm::grouped(true).metrics(t);
        Self {
            // A card's rows run to its edges, as an iOS grouped list's
            // cells do: the row pads its mark in.
            inset: super::tokens::phone::page_margin(),
            pad: m.pl,
            end_pad: m.pr,
            // The Sessions page's leading column: its step up to the
            // grid's text cap, then as wide as the grown mark and a step.
            slot: ((s.s5 + s.s1) * t.type_scale.min(crate::desk::accessibility::GRID_CAP))
                .max(t.icon.size.md + s.s1),
            gap: m.gap,
            ty: t.phone,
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

    /// The marks' column cell for `mark`: a square centred on the title's
    /// line on a desktop; on a phone at the column's leading edge, as the
    /// Sessions page sets its marks.
    pub(super) fn mark_cell(&self, key: String, mark: El) -> El {
        row().key(key).w(self.slot).items_center().child(mark)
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
    let name = if t.large_text() {
        name.wrap()
    } else {
        name.truncate()
    };
    row()
        .key(element_keys::palette_section(at))
        .w_full()
        .pl(g.pad)
        .pr(g.end_pad)
        .pt(heading_top(at, t))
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
    results = {
        let margin = super::tokens::phone::page_margin();
        // An unsectioned list (Themes) keeps a heading's room above it.
        let top = if headings.is_empty() { t.space.s4 } else { 0.0 };
        // Headings carry their own spacing; do not add it twice between
        // every heading and card in a short keyboard viewport.
        results.px(margin).pt(top).pb(t.space.s4)
    };
    for (title, range) in runs(headings, hits.len()) {
        if let Some(title) = title {
            results = results.child(heading(title, range.clone(), g, t));
        }
        results = results.child(card(rows, hits, range));
    }
    results
}

/// The words an empty list says, by mode and what a path search is doing.
/// `None` while a fast search is still landing, so no note flashes before
/// its answer.
fn empty_note(desk: &Desk) -> Option<&str> {
    if let Some(s) = desk.connection.paths.as_ref() {
        if s.says_searching() {
            return Some("Searching…");
        }
        if s.searching() {
            return None;
        }
        if let Some(note) = s.note.as_deref() {
            return Some(note);
        }
    }
    Some(match desk.palette_mode {
        Mode::Screens => desk.connection.resources.screens.empty_text(),
        Mode::SplitHosts => "No other host is reachable. Add one in Settings → Remote hosts.",
        _ => "Nothing matches",
    })
}

/// A search's note under the rows, on the titles' column.
fn note_line(note: String, g: &Grid, t: &Tokens) -> El {
    el().w_full()
        .pl(g.text() - super::tokens::phone::page_margin())
        .pr(g.end_pad)
        .py(t.space.s1)
        .child(
            text(note)
                .font(g.ty.caption)
                .color(t.roles.text.dim.paint()),
        )
}

/// What stands in the list when it has no rows, or a note under them.
fn notes(desk: &Desk, results: El, hits: &[Hit], g: &Grid, t: &Tokens) -> El {
    let query = desk.palette_query.text.trim();
    if hits.is_empty() {
        if desk.connection.paths.is_none() && !query.is_empty() {
            return results.child(no_results(query, desk.palette_mode, g, t));
        }
        return match empty_note(desk) {
            Some(words) => results.child(empty_state(None, words, None, &g.ty, t)),
            None => results,
        };
    }
    match desk.connection.paths.as_ref().and_then(|s| s.note.clone()) {
        Some(note) => results.child(note_line(note, g, t)),
        None => results,
    }
}

fn rows<'a>(desk: &'a Desk, t: &'a Tokens, g: &Grid, hits: &[Hit], bare_themes: bool) -> Rows<'a> {
    let current_terminal = desk.shown_resource().cloned();
    Rows {
        desk,
        t,
        grid: *g,
        picked: desk.selected_row(hits),
        ground: card_fill(t),
        bare_themes,
        shown: desk.addressable(),
        current_terminal,
        current_session: desk.selected_session_name(),
        kept_theme: desk.kept_theme().map(|theme| theme.id),
        checks: hits.iter().any(|hit| rows::can_be_current(&hit.item)),
    }
}

/// The list that scrolls, the page's height. A row cut by the edge fades
/// rather than slicing mid-glyph, and says more lies below.
fn scroller(content: El, t: &Tokens) -> El {
    let list = col()
        .key("palette-scroll")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .child(content);
    list.grow(1.0)
        .scroll_edge_fade(t.space.s4)
        .scroll_margin(t.space.s4)
}

/// The room over a section's heading: less over the list's first.
const fn heading_top(at: usize, t: &Tokens) -> f32 {
    if at == 0 { t.space.s1 } else { t.space.s2 }
}

/// `top` is the room above the panel (a phone's top inset); a short window
/// scrolls its rows.
pub(super) fn view(desk: &Desk, p: &Tokens, top: f32) -> El {
    let t = p;
    let mode = desk.palette_mode;
    let g = Grid::new(t);
    let hits = desk.palette_rows();
    let hits = &hits[..mode.rendered_rows(hits.len())];
    let headings = desk.palette_headings(hits);
    let bare = matches!(mode, Mode::Themes) || !headings.is_empty();
    let rows = rows(desk, t, &g, hits, bare);
    let results = notes(desk, list(&rows, hits, &headings), hits, &g, t);
    page::view(&rows, scroller(results, t), top)
}

/// What a mode lists, for the hint under a search that found nothing.
const fn try_hint(mode: Mode) -> &'static str {
    match mode {
        Mode::All => "Try a command, session or pane name.",
        Mode::Tabs => "Try another tab name or number.",
        Mode::Sessions => "Type a new session name or search for a conversation.",
        Mode::Themes => "Try a theme name.",
        Mode::Paths => "Try another file or folder name.",
        Mode::Screens => "Try a display or window name.",
        Mode::SplitHosts => "Try a host name, Right or Down.",
        Mode::Mirror(_) => "Try a pane name.",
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

#[cfg(test)]
mod tests;
