//! Keyboard hints for the result that Return will activate.

use super::super::overlay::shortcut_text;
use super::{Grid, Tokens};
use crate::palette::{Mode, Target};
use crate::ui::tokens::Paint;
use rune::{El, row, text};

pub(super) fn return_verb(target: &Target, mode: Mode) -> &'static str {
    match target {
        Target::NewSession(_) | Target::NewWorktree(_) => "create",
        Target::Popup(_) | Target::RunInTab(_) | Target::Action(_) | Target::PinSession(..) => {
            "run"
        }
        Target::Path(_) => "insert",
        Target::Theme(_) if mode == Mode::Themes => "keep",
        Target::Theme(_) | Target::SidebarView(_) => "apply",
        Target::Session(_) | Target::Tab { .. } | Target::Terminal { .. } => "switch",
        Target::SplitHost(..) => "split",
        Target::Screen(..) | Target::StartMirror(..) => "mirror",
        Target::StopForward(_) | Target::StopForwards => "stop",
        Target::Setting(_) => "select",
        _ => "open",
    }
}

/// A key and what it does in the palette's quiet, unboxed voice, as the
/// rows draw their shortcuts: the footer stays subordinate to the results.
fn hint(key: &'static str, what: &'static str, t: &Tokens) -> El {
    row()
        .gap(t.space.s1)
        .items_center()
        .child(shortcut_text(key, t))
        .child(
            text(what)
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint()),
        )
}

/// Navigation stays at the leading edge. The field speaks the same instructions.
pub(super) fn footer(g: &Grid, t: &Tokens, verb: Option<&'static str>, multiple: bool) -> El {
    row()
        .key("palette-footer")
        .w_full()
        .pl(g.lead())
        .pr(g.inset + g.end_pad)
        .py(t.space.s2)
        .items_center()
        .justify_between()
        .gap(t.space.s3)
        .flex_wrap()
        .a11y_hidden()
        .child(
            row()
                .items_center()
                .gap(t.space.s3)
                .children(multiple.then(|| hint("↑↓", "move", t).key("palette-move")))
                .child(hint("esc", "close", t)),
        )
        .children(verb.map(|what| hint("↩", what, t).key("palette-return")))
}
