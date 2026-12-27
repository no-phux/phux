//! The sidebar: the work on every machine, organized by a view. What the
//! list nests by (machine, project, session, state, kind), which machines
//! and rows it shows, their order, what starts folded and how dense it
//! draws are `[sidebar.views]` configuration, read by the shared outline
//! engine (`phux_client_runtime::outline`); `outline` here turns the window's
//! knowledge into its facts and draws what it returns. Any group folds;
//! sessions drag to reorder and rows drag onto another session. With the
//! sidebar docked these rows are the tabs, and the title bar has none
//! (`tab-bar = "auto"`).
//!
//! Rows are phux's own (OWN), drawn only from the window's tokens:
//! the kit's `SidebarRow` has no inline members on a draggable row, no status
//! words and no variable pitch. They sit in one source list, as the kit's
//! `Sidebar` keeps them: a single Tab stop whose arrows move the selection.

use rune::El;

use super::state_marks::dot_size;
use super::{Paint, Tokens};
use crate::host_color;

/// What an open host's note says when its sessions can't be listed: phux
/// lists it again on its own, so the words never wait on a press.
pub(in crate::ui) const UNREACHABLE: &str = "Can't reach this host. phux keeps checking.";

mod items;
pub(crate) use outline::session_fold;
pub(in crate::ui) use outline::{Listing, Model, Source, Unit};
mod row;
pub(in crate::ui) use row::doing;
mod outline;

/// What leads a session's name, on every surface that heads one: its
/// machine's dot (another machine's), its own `[[sessions]]` colour, and the
/// branch of a linked worktree. `ground` is what the dots sit on.
pub(in crate::ui) fn session_marks(
    host: Option<&str>,
    color: Option<u32>,
    branch: bool,
    ground: rune::Color,
    t: &Tokens,
) -> impl Iterator<Item = El> {
    [
        host.map(|host| host_color::dot(host, dot_size(t), ground)),
        color.map(|rgb| host_color::mark(rgb, dot_size(t), ground)),
        branch.then(|| branch_mark(t)),
    ]
    .into_iter()
    .flatten()
}

/// A linked worktree's branch, drawn in the same icon language as its controls.
fn branch_mark(t: &Tokens) -> El {
    rune::icon(&super::icons::BRANCH, t.icon.size.sm)
        .color(t.roles.text.dim.paint())
        .a11y_hidden()
}
