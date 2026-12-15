//! The changes sheet: the checkout's files on the left, the picked file's
//! diff on the right. It shows; it never stages or writes.
//!
//! The diff draws on the `diff.*` roles, never a status wash (D8): kit
//! `DiffView` tints its lines from the status tones and solves its own
//! syntax hues, so the runs stay phux's own on the tokens.

use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::ButtonVariant;

use super::controller::Changes;
use super::presentation::{Line, Listing, Row};
use crate::desk::Desk;
use crate::ui::delay::Waits;
use crate::ui::tokens::SheetWidth;
use crate::ui::tokens::Voice;
use crate::ui::tokens::layout::CHANGES as EXTENTS;
use crate::ui::{Paint, Sheet, Size, Tokens, button, delay, lifted};

fn note(words: &str, t: &Tokens) -> El {
    text(words.to_owned())
        .w_full()
        .wrap_anywhere()
        .font(t.ty.label)
        .color(t.roles.text.dim.paint())
}

fn message(title: &'static str, detail: &str, t: &Tokens) -> El {
    col()
        .key("changes-message")
        .w_full()
        .padding(t.space.sheet_pad)
        .gap(t.space.s1)
        .child(
            text(title)
                .w_full()
                .wrap()
                .font(t.ty.label.semibold())
                .color(t.roles.text.text.paint())
                .role("heading")
                .level(3),
        )
        .child(note(detail, t))
}

/// Said only once the read takes long enough to notice; until then the
/// place it fills is blank, at its size.
fn loading(title: &'static str, waits: &Waits, t: &Tokens) -> El {
    let said = row()
        .key("changes-loading")
        .w_full()
        .padding(t.space.sheet_pad)
        .gap(t.space.s2)
        .items_center()
        .child(delay::spinner(
            "changes-loading-spinner",
            t.icon.size.sm,
            waits,
            t,
        ))
        .child(
            text(title)
                .min_w(0.0)
                .shrink()
                .wrap()
                .font(t.ty.label)
                .color(t.roles.text.dim.paint())
                .role("status"),
        );
    delay::shown(said, waits, t)
}

fn scrolls(key: &'static str) -> El {
    col().key(key).h_full().min_h(0.0).scroll(rune::ScrollSpec {
        stick_bottom: false,
    })
}

/// A file's status letter in the diff's own inks: added and deleted read
/// as the diff does, everything else quiet.
fn code_ink(code: &str, t: &Tokens) -> Color {
    let d = &t.roles.diff;
    match code.trim() {
        "A" | "??" => d.add_text.paint(),
        "D" => d.remove_text.paint(),
        _ => t.roles.text.dim.paint(),
    }
}

fn file_parts(path: &str) -> (&str, Option<&str>) {
    path.rsplit_once('/')
        .map_or((path, None), |(dir, name)| (name, Some(dir)))
}

fn full_name(file: &Row) -> String {
    file.from.as_ref().map_or_else(
        || file.path.clone(),
        |from| format!("{from} → {}", file.path),
    )
}

/// The file and its directory share a leading edge. Stage and line counts
/// have their own trailing column so neither has to squeeze onto the name.
fn file_row(file: &Row, index: usize, picked: bool, t: &Tokens) -> El {
    let s = &t.space;
    let (name, dir) = file_parts(&file.path);
    let has_counts = !file.counts.is_empty();
    let mut label = format!("{}, {}", full_name(file), file.state);
    if has_counts {
        label.push(' ');
        label.push_str(&file.counts);
    }
    let dim = t.roles.text.dim.paint();
    let code = text(file.code.clone())
        .w(t.icon.size.xl)
        .align(rune::Align::Center)
        .font(t.ty.mono)
        .color(code_ink(&file.code, t));
    let identity = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            text(name.to_owned())
                .font(t.ty.label.semibold())
                .color(t.roles.text.text.paint())
                .truncate(),
        )
        .children(dir.map(|dir| {
            text(dir.to_owned())
                .font(t.ty.mono_caption)
                .color(dim)
                .truncate_middle()
        }));
    let detail = col()
        .max_w(s.s16 + s.s6)
        .min_w(0.0)
        .shrink()
        .items_end()
        .child(text(file.state).font(t.ty.caption).color(dim).truncate())
        .children(has_counts.then(|| {
            text(file.counts.clone())
                .font(t.ty.readout)
                .color(dim)
                .truncate()
        }));
    let base = row()
        .key(format!("changes-row-{index}"))
        .w_full()
        .min_h(s.row_h_touch)
        .px(s.row_inset_x)
        .py(s.s2)
        .gap(s.s2)
        .items_start()
        .radius(t.radius.sm)
        .role("option")
        .label(label)
        .focusable(true)
        .focus_selected(picked)
        .child(code.a11y_hidden())
        .child(identity.a11y_hidden())
        .child(detail.a11y_hidden());
    // The shared selection face keeps a Highlight bar when forced colours
    // remove the wash, as well as the ordinary selected fill and edge.
    let base = if picked { lifted(base, t) } else { base };
    t.kit
        .interactive(base)
        .cursor(Cursor::Pointer)
        .on_press(move |d: &mut Desk, tx: &mut rune::Tx| d.pick_change(index, tx))
}

fn diff_title(file: &Row, t: &Tokens) -> El {
    let (name, dir) = file_parts(&file.path);
    let location = match &file.from {
        Some(_) => Some(full_name(file)),
        None => dir.map(str::to_owned),
    };
    col()
        .w_full()
        .px(t.space.sheet_pad)
        .py(t.space.s3)
        .gap(t.space.s0_5)
        .child(
            text(name.to_owned())
                .key("changes-diff-title")
                .role("heading")
                .level(3)
                .w_full()
                .wrap_anywhere()
                .font(t.ty.body.semibold())
                .color(t.roles.text.text.paint()),
        )
        .children(location.map(|location| {
            text(location)
                .w_full()
                .wrap_anywhere()
                .font(t.ty.mono_caption)
                .color(t.roles.text.dim.paint())
        }))
}

/// A run of diff lines: added and removed over their diff fills, in the
/// diff's text inks; hunk headers in the accent's text ink.
fn run(kind: Line, lines: &str, t: &Tokens) -> El {
    let d = &t.roles.diff;
    let r = &t.roles;
    let (ink, fill) = match kind {
        Line::Added => (d.add_text, Some(d.add)),
        Line::Removed => (d.remove_text, Some(d.remove)),
        Line::Hunk => (r.accent.accent_text, None),
        Line::Meta => (r.text.dim, None),
        Line::Context => (r.text.text, None),
    };
    let e = el().w_full().px(t.space.sheet_pad);
    let e = match fill {
        Some(fill) => e.fill(fill.paint()),
        None => e,
    };
    e.child(
        text(lines.to_owned())
            .selectable(true)
            .wrap_anywhere()
            .w_full()
            .font(t.ty.mono)
            .color(ink.paint()),
    )
}

/// The diff on screen under its own file's name: `picked`'s once it
/// lands, the file picked before's until then.
fn diff_pane(picked: &Row, changes: &Changes, waits: &Waits, t: &Tokens) -> El {
    let diff = changes.diff.as_ref();
    let file = changes.diff_row().unwrap_or(picked);
    let pane = scrolls(crate::desk::DIFF_PANE)
        .grow(1.0)
        .min_w(0.0)
        .pb(t.space.s2)
        .child(diff_title(file, t))
        .child(rune::rule(t.space.hairline, t.roles.border.base.paint()).w_full());
    match diff {
        None => pane.child(loading("Reading file diff…", waits, t)),
        Some(Err(words)) => pane.child(
            message("Diff unavailable", words, t)
                .role("status")
                .child(note("Use Refresh to try this file again.", t)),
        ),
        Some(Ok(diff)) => pane
            .children(diff.note.as_deref().map(|words| {
                el().w_full()
                    .padding(t.space.sheet_pad)
                    .child(note(words, t).key("changes-message"))
            }))
            .child(
                el().w_full()
                    .child(
                        col()
                            .key(crate::desk::DIFF_SELECTION)
                            .w_full()
                            .py(t.space.s2)
                            .selection_group(true)
                            .children(diff.runs.iter().map(|(kind, lines)| run(*kind, lines, t))),
                    )
                    // The last diff stays while the next is read, dimmed
                    // once that takes long enough to notice.
                    .children(
                        changes
                            .diff_stale()
                            .then(|| delay::veil("changes-diff-stale", waits, t)),
                    ),
            ),
    }
}

/// The summary line over the columns: blank, at its height, until the
/// first answer says what it is.
fn summary(words: Option<&str>, t: &Tokens) -> El {
    let s = &t.space;
    let line = text(words.unwrap_or(" ").to_owned())
        .w_full()
        .px(s.sheet_pad)
        .py(s.s2)
        .font(t.ty.caption)
        .color(t.roles.text.dim.paint())
        .wrap_anywhere();
    match words {
        Some(_) => line.key("changes-summary"),
        None => line.key("changes-summary-blank").a11y_hidden(),
    }
}

/// The files on the left, `right` beside them, at the body's full height.
fn columns(files: Vec<El>, right: El, t: &Tokens) -> El {
    let s = &t.space;
    let r = &t.roles;
    row()
        .key("changes-columns")
        .w_full()
        .h(EXTENTS.body_h)
        .child(
            scrolls("changes-files")
                // Keep most of the available width for the diff, even at
                // the desktop minimum, without wasting it on a wide rail.
                .w_frac(0.4)
                .max_w(EXTENTS.list_w)
                .min_w(0.0)
                .padding(s.s2)
                .fill(r.layer.sidebar.paint())
                .role("listbox")
                .label("Changed files")
                .children(files),
        )
        .child(
            el().w(s.hairline)
                .h_full()
                .fill(r.border.base.paint())
                .a11y_hidden(),
        )
        .child(right)
}

/// The summary, a rule, and what goes under them.
fn framed(summary: El, body: El, t: &Tokens) -> El {
    col()
        .w_full()
        .child(summary)
        .child(rune::rule(t.space.hairline, t.roles.border.base.paint()).w_full())
        .child(body)
}

/// Before the first answer: the sheet at the size its answer will most
/// likely have, its columns empty, so the files arrive into place.
fn first_read(waits: &Waits, t: &Tokens) -> El {
    let right = col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(loading("Reading checkout…", waits, t));
    framed(summary(None, t), columns(Vec::new(), right, t), t)
}

fn review(listing: &Listing, changes: &Changes, waits: &Waits, t: &Tokens) -> El {
    let result = listing.rows.get(changes.picked).map_or_else(
        || {
            message(
                "No changed files",
                "When you make a change in this checkout, use Refresh to see it here.",
                t,
            )
            .role("status")
        },
        |file| {
            let files = (listing.rows.iter().enumerate())
                .map(|(i, file)| file_row(file, i, i == changes.picked, t))
                .collect();
            columns(files, diff_pane(file, changes, waits, t), t)
        },
    );
    framed(summary(Some(&listing.summary), t), result, t)
}

/// Refresh, and beside it, once a refresh takes long enough to notice, the
/// spinner that says it is under way. Its place is kept either way, so the
/// button never moves.
fn refresh(changes: &Changes, waits: &Waits, t: &Tokens) -> El {
    let press = button(
        "changes-refresh",
        "Refresh",
        ButtonVariant::Outline,
        Size::SMALL,
        t,
    )
    .on_press(Desk::refresh_changes);
    let size = t.icon.size.sm;
    let slot = el().size(size, size).center().children(
        changes
            .refreshing()
            .then(|| delay::spinner("changes-refreshing", size, waits, t)),
    );
    row()
        .items_center()
        .gap(t.space.s2)
        .child(slot)
        .child(press)
}

pub(crate) fn view(desk: &Desk, t: &Tokens) -> El {
    let changes = &desk.connection.changes;
    let waits = &desk.waits;
    let body = match &changes.listing {
        None => first_read(waits, t),
        Some(Err(words)) => message("Couldn’t read checkout", words, t).role("alert"),
        Some(Ok(listing)) => review(listing, changes, waits, t),
    };
    let picks = (!changes.rows().is_empty()).then_some(("↑↓", "pick file"));
    let hints = picks
        .into_iter()
        .chain([("r", "refresh"), ("esc", "close")]);
    Sheet::new("changes", "Changes", SheetWidth::Split, Desk::close_changes)
        .aside(refresh(changes, waits, t))
        .flush()
        .hints(hints.collect())
        .build(desk, body, t)
}

#[cfg(test)]
mod tests;
