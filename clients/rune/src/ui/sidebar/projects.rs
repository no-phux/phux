//! A linked worktree's mark (ADR-0168). Grouping by project is the
//! outline's; its heading is the outline's group heading.

use rune::El;

use super::super::{Paint, Tokens, icons};

/// A linked worktree's branch, drawn in the same icon language as its controls.
pub(super) fn branch_mark(t: &Tokens) -> El {
    rune::icon(&icons::BRANCH, t.icon.size.sm)
        .color(t.roles.text.dim.paint())
        .a11y_hidden()
}
