//! The sidebar as its view nests it. Everything the window knows becomes
//! flat facts for the shared outline engine: each machine (this one, a hub's
//! satellites, every registered machine), each session on it, and each row
//! (a tab, or a resource no tab holds). The engine nests, filters, orders and
//! folds them as `[sidebar.views]` says; this draws what it returns. There is
//! one path for every machine, so another machine's sessions are ordinary
//! groups that fold like any other.

use phux_client_runtime::outline::Density;
use rune::{El, col, row};

use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens};

mod drawn;
mod model;
mod paint;
pub(crate) use drawn::{Drawn, drawn};
pub(super) use model::{Model, Satellite};
pub(super) use paint::Painter;

/// A fold's disclosure: right while folded, down while open.
pub(super) fn chevron(folded: bool, t: &Tokens) -> El {
    let icon = if folded {
        &super::super::icons::CHEVRON_RIGHT
    } else {
        &super::super::icons::CHEVRON
    };
    row().w(t.space.s6).center().child(
        rune::icon(icon, t.icon.size.xs)
            .color(t.roles.text.faint.paint())
            .a11y_hidden(),
    )
}

/// The list's container, at the view's density.
pub(super) fn list(desk: &Desk, t: &Tokens) -> El {
    let compact = desk.views.spec.density == Density::Compact;
    col()
        .key("sidebar-list")
        .role("list")
        .label("Sessions")
        .focus_group()
        .focus_follows()
        .w_full()
        .gap(if compact { 0.0 } else { t.space.s0_5 })
        .px(t.space.s2)
}
