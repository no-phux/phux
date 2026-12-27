//! What floats over the terminals: the find bar, a held-⌘ link's underline,
//! the one notification stack (`stack`), and, while history is scrolled
//! back, a position rail and a way back to live. Also the overlays' shared
//! pieces: their extents, glass, the notification card, icon buttons and
//! key hints.

pub(super) use super::tokens::layout::OVERLAY as EXTENTS;
use crate::ui::controls::{Edging, Surface};
use phux_design::State;
use phux_protocol::ids::ResourceId;
use rune::{El, TextStyle, el, row, text, text_input};

use super::badge;
use super::tokens::{Paint, Tokens};
use crate::desk::{Desk, Notice, NoticeKind};
use crate::grid::Metrics;
use crate::host_color::named;

pub(crate) mod notice_card;
pub(in crate::ui) mod phone_toast;
mod stack;
pub(super) use stack::notices;

pub(super) use super::tokens::GlassSurface as Glass;

/// The held-⌘ link's underline, in grid points: a hairline of the accent's
/// text ink.
pub(super) fn link_underline(desk: &Desk, id: &ResourceId, m: &Metrics, p: &Tokens) -> Vec<El> {
    let t = p;
    let Some((_, link)) = desk.pointer.hover.as_ref().filter(|(t, _)| t == id) else {
        return Vec::new();
    };
    let thick = t.space.hairline;
    let text_ink = t.roles.accent.accent_text.paint();
    link.spans
        .iter()
        .map(|&(row, start, end)| {
            el().absolute(
                f32::from(start) * m.cell_w,
                f32::from(row + 1) * m.cell_h - thick,
            )
            .w(f32::from(end.saturating_sub(start)) * m.cell_w)
            .h(thick)
            .fill(text_ink)
            .inert()
        })
        .collect()
}

/// A key and what it does, as a sheet's footer lists them.
pub(crate) fn key_hint(key: &'static str, what: &'static str, t: &Tokens) -> El {
    row()
        .gap(t.space.s1)
        .items_center()
        .child(super::keycap(key, t))
        .child(
            text(what)
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint()),
        )
}

/// The machine a notice is about, when it names one.
fn named_machine<'a>(desk: &'a Desk, text: &str) -> Option<&'a str> {
    let hosts = desk.machines.hosts.iter().map(|host| host.name.as_str());
    named(text, std::iter::once(crate::machines::LOCAL).chain(hosts))
}

/// A notice's words, wrapping; read when it comes, an error at once. An
/// error carries the failed mark beside its words, never colour alone.
pub(super) fn notice_words(notice: &Notice, t: &Tokens) -> El {
    marked(notice, notice_text(notice, t), t.icon.size.sm, t)
}

/// `words`, growing, with an error's failed mark of `size` beside them.
fn marked(notice: &Notice, words: El, size: f32, t: &Tokens) -> El {
    let words = words.grow(1.0).min_w(0.0);
    match notice.kind {
        NoticeKind::Error => row()
            .gap(t.space.icon_gap)
            .items_center()
            .grow(1.0)
            .min_w(0.0)
            .child(badge::mark(t, State::Failed, size).a11y_hidden())
            .child(words),
        NoticeKind::Info | NoticeKind::Tip => words,
    }
}

/// How a notice is announced: an error at once, the rest when quiet.
const fn notice_role(notice: &Notice) -> &'static str {
    match notice.kind {
        NoticeKind::Error => "alert",
        NoticeKind::Info | NoticeKind::Tip => "status",
    }
}

/// The full announcement, shared by the desktop/inbox and scrolling phone.
fn notice_text(notice: &Notice, t: &Tokens) -> El {
    let ink = match notice.kind {
        NoticeKind::Info | NoticeKind::Tip => t.roles.text.dim,
        NoticeKind::Error => t.roles.text.text,
    };
    text(notice.text.clone())
        .role(notice_role(notice))
        .font(t.ty.caption)
        .color(ink.paint())
        .wrap()
}

/// The same editor and search callbacks in the desktop toolbar and phone dock.
pub(super) fn find_editor(desk: &Desk, miss: bool, font: TextStyle, t: &Tokens) -> El {
    let r = &t.roles;
    text_input(&desk.connection.find_query, font)
        .key("find-query")
        .label("Find in terminal")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(r.text.text.paint())
        .placeholder("Find", r.text.faint.paint())
        .invalid(miss)
        .on_edit(|d: &mut Desk| &mut d.connection.find_query)
        .on_input_key(|d: &mut Desk, event, tx| d.find_key(event, tx))
        .on_input_change(|d: &mut Desk, _| d.run_search())
}

mod history;
pub(super) use history::{history, in_history};

#[cfg(test)]
mod tests;
