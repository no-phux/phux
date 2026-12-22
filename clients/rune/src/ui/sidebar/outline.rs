//! The sidebar as its view nests it. Everything the window knows becomes
//! flat facts for the shared outline engine: each machine (this one, a hub's
//! satellites, every registered machine), each session on it, and each row
//! (a tab, or a resource no tab holds). The engine nests, filters, orders and
//! folds them as `[sidebar.views]` says; this draws what it returns. There is
//! one path for every machine, so another machine's sessions are ordinary
//! groups that fold like any other.

use rune::{El, col, row};

use crate::ui::tokens::{Paint, Tokens};

mod drawn;
mod model;
mod paint;
pub(crate) use drawn::{Drawn, drawn, session_fold};
pub(in crate::ui) use model::{Listing, Model, Satellite, Source, Unit};
pub(super) use paint::Painter;

/// A fold's disclosure: right while folded, down while open.
pub(super) fn chevron(folded: bool, t: &Tokens) -> El {
    row().w(t.space.s6).center().child(
        crate::ui::rows::disclosure(folded, t.icon.size.sm, t)
            .group_color(t.roles.text.text.paint()),
    )
}

/// The list's container, at the window's density (`t.list`).
pub(super) fn list(t: &Tokens) -> El {
    col()
        .key("sidebar-list")
        // Sessions hold rows, and folds open and close: an outline, which
        // a screen reader walks as a tree of items.
        .role("tree")
        .label("Sessions")
        .focus_group()
        .focus_follows()
        .w_full()
        // The room between rows is each row's own (`Painter::slot`), so it
        // closes with a row that shuts instead of snapping shut after it.
        .px(t.space.s2)
}
