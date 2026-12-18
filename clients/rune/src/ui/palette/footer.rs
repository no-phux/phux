//! Keyboard hints for the result that Return will activate.

use super::{Grid, Tokens};
use crate::palette::{Mode, Target};
use crate::ui::key_hint;
use rune::{El, row};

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
                .children(multiple.then(|| key_hint("↑↓", "move", t).key("palette-move")))
                .child(key_hint("esc", "close", t)),
        )
        .children(verb.map(|what| key_hint("↩", what, t).key("palette-return")))
}
