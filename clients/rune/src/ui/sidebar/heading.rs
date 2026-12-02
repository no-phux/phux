//! The sidebar's one section heading: a machine's, a project's, a state or
//! kind group's and a session's, each a level in one table of type, ink
//! and spacing, with one disclosure. A heading's fold is a trailing
//! chevron after its counts: shown while folded, under the pointer while
//! open, saying what it shows or hides.

use rune::{El, TextStyle, row, text};

use super::super::under_pointer;
use crate::ui::tokens::{Paint, Tokens, Voice};

/// Where a heading sits in the sidebar's outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    /// Another machine: a section of its own, not a row of the session
    /// above it.
    Host,
    /// A project: the loudest heading, above the sessions it holds.
    Project,
    /// A state or kind: a quiet caption over its rows.
    Group,
    /// A session: a quiet caption over its rows, its left edge on their
    /// tiles' and room above it, as a launcher labels a group.
    Session,
}

impl Level {
    /// The room above the heading, which sets it apart from what came
    /// before.
    const fn top(self, t: &Tokens) -> f32 {
        match self {
            Self::Host | Self::Project | Self::Group => t.space.s3,
            Self::Session => t.space.s1,
        }
    }

    const fn gap(self, t: &Tokens) -> f32 {
        match self {
            Self::Session => t.space.icon_gap,
            Self::Host | Self::Project | Self::Group => t.space.s2,
        }
    }

    /// The title's type.
    pub(super) fn font(self, t: &Tokens) -> TextStyle {
        match self {
            Self::Host => t.ty.label,
            Self::Project => t.ty.label.semibold(),
            Self::Group => t.ty.caption.semibold(),
            Self::Session => t.ty.caption.medium(),
        }
    }

    /// The title's ink: a machine and a project name what they hold; a
    /// group and a session step back so their rows lead.
    pub(super) const fn ink(self, t: &Tokens) -> phux_design::Rgba8 {
        match self {
            Self::Host | Self::Project => t.roles.text.text,
            Self::Group | Self::Session => t.roles.text.dim,
        }
    }

    /// What its fold shows and hides.
    const fn holds(self) -> &'static str {
        match self {
            Self::Host | Self::Project => "sessions",
            Self::Group | Self::Session => "rows",
        }
    }

    /// The heading's line, keyed `key`: its height, its room above and
    /// its insets, a hover group for its revealed parts.
    pub(super) fn shell(self, key: impl Into<String>, t: &Tokens) -> El {
        let s = &t.space;
        let line = row().key(key).w_full();
        // A machine's line stands a row tall; the others take the
        // pointer's least height.
        let line = match self {
            Self::Host => line.h(s.row_h),
            Self::Project | Self::Group | Self::Session => line.min_h(s.pointer_min),
        };
        line.mt(self.top(t))
            .pl(s.s1)
            .pr(s.s2)
            .gap(self.gap(t))
            .radius(t.radius.sm)
            .items_center()
            .hover_group()
    }

    /// The heading's title, truncating into the room left.
    pub(super) fn title(self, words: impl Into<String>, t: &Tokens) -> El {
        text(words.into())
            .font(self.font(t))
            .color(self.ink(t).paint())
            .truncate()
            .grow(1.0)
    }

    /// What the fold's press does, for its tooltip.
    pub(super) fn fold_help(self, folded: bool) -> String {
        let verb = if folded { "Show" } else { "Hide" };
        format!("{verb} {}", self.holds())
    }
}

/// The fold's chevron: shown while folded, else under the pointer.
pub(super) fn disclosure(folded: bool, t: &Tokens) -> El {
    folded_or_hovered(super::outline::chevron(folded, t), folded)
}

/// `e` always while folded, so the way back is in sight and in reach;
/// while open, under the pointer.
pub(super) fn folded_or_hovered(e: El, folded: bool) -> El {
    if folded { e } else { under_pointer(e) }
}
