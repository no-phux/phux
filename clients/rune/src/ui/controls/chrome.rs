//! The pieces every surface's frame is made of: the rules between its
//! parts, and the foot that teaches its keys.

use rune::{El, el, row};

use crate::ui::key_hint;
use crate::ui::tokens::{Paint, Tokens};

/// A hairline rule, in one of two weights. Both take whole device pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// Between the parts of one surface: a header from its body, a body
    /// from its foot, one item from the next in a drawer.
    Muted,
    /// Between the rows of a grouped list on an opaque card, where each
    /// row is its own thing: Settings' rows, the permissions, the keys.
    Strong,
}

impl Rule {
    fn ink(self, t: &Tokens) -> rune::Color {
        match self {
            Self::Muted => t.roles.border.muted.paint(),
            Self::Strong => t.roles.border.base.paint(),
        }
    }

    /// The rule across its parent. Drawing only: it says nothing to a
    /// screen reader, which hears the parts it divides.
    pub(crate) fn line(self, t: &Tokens) -> El {
        rune::rule(t.space.hairline, self.ink(t))
            .w_full()
            .a11y_hidden()
    }

    /// The rule `inset` in from both edges of its parent, as list rules run
    /// under their rows' text.
    pub(crate) fn inset(self, inset: f32, t: &Tokens) -> El {
        el().w_full().px(inset).child(self.line(t)).a11y_hidden()
    }

    /// The rule from `lead` in to the trailing edge, as a grouped list's
    /// separators start at its titles' column.
    pub(crate) fn from(self, lead: f32, t: &Tokens) -> El {
        el().w_full().pl(lead).child(self.line(t)).a11y_hidden()
    }
}

/// A foot's keys: each chord and what it does, in one row. Only the keys
/// that apply now belong here, never one that does nothing.
pub(crate) fn footer_hints(hints: &[(&'static str, &'static str)], t: &Tokens) -> El {
    row()
        .gap(t.space.s3)
        .min_w(0.0)
        .flex_wrap()
        .items_center()
        .children(hints.iter().map(|&(key, what)| key_hint(key, what, t)))
}
