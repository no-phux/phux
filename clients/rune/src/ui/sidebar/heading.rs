//! The sidebar's one section heading: a machine's, a project's, a state or
//! kind group's and a session's, each a level in one table of type, ink
//! and spacing. Sessions keep their own leading fold control; other
//! groups disclose at the trailing edge.

use rune::{El, TextStyle, el, row, text};

use super::super::motion;
use super::super::state_marks::{Counts, attention_count, attention_dot};
// Expanded groups keep their disclosure in sight, like sessions.
pub(super) use super::outline::chevron as disclosure;
use crate::ui::tokens::{Paint, Tokens, Voice};

/// Where a heading sits in the sidebar's outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    /// Another machine: a section of its own, not a row of the session
    /// above it.
    Host,
    /// A project: a quiet heading above the sessions it holds.
    Project,
    /// A state or kind: a quiet caption over its rows.
    Group,
    /// A session: a label above its rows or a caption on a merged row.
    Session,
}

impl Level {
    /// The room above the heading, which sets it apart from what came
    /// before.
    const fn top(self, t: &Tokens) -> f32 {
        match self {
            Self::Host | Self::Project | Self::Group => t.space.s3,
            Self::Session => t.space.s2,
        }
    }

    const fn gap(self, t: &Tokens) -> f32 {
        match self {
            Self::Session => t.space.s1,
            Self::Host | Self::Project | Self::Group => t.space.s2,
        }
    }

    /// The title's type.
    pub(super) fn font(self, t: &Tokens) -> TextStyle {
        match self {
            Self::Host | Self::Project => t.ty.label.semibold(),
            Self::Group | Self::Session => t.ty.caption.semibold(),
        }
    }

    /// The title's ink: every heading steps back in the secondary ink so
    /// its rows lead, while the weight and size keep the levels distinct.
    pub(super) const fn ink(self, t: &Tokens) -> phux_design::Rgba8 {
        let _ = self;
        t.roles.text.dim
    }

    /// The heading's line, keyed `key`: its height, its room above and
    /// its insets, a hover group for its revealed parts.
    pub(crate) fn shell(self, key: impl rune::IntoMemoKey, t: &Tokens) -> El {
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
            .radius(t.radius.md)
            .items_center()
            .hover_group()
    }

    /// The heading's title, truncating into the room left.
    pub(crate) fn title(self, words: impl Into<String>, t: &Tokens) -> El {
        text(words.into())
            .font(self.font(t))
            .color(self.ink(t).paint())
            .group_color(t.roles.text.text.paint())
            .truncate()
            .grow(1.0)
    }

    /// The parent tree item already speaks the full title.
    pub(super) fn tree_title(self, words: &str, t: &Tokens) -> El {
        self.title(words, t)
            .min_w(0.0)
            .help_when_truncated(words)
            .a11y_hidden()
    }

    /// What the fold's press does, for its tooltip.
    pub(super) fn fold_help(self, folded: bool) -> String {
        let verb = if folded { "Expand" } else { "Collapse" };
        let kind = match self {
            Self::Host => "host",
            Self::Project => "project",
            Self::Group => "group",
            Self::Session => "session",
        };
        format!("{verb} {kind}")
    }
}

/// The name's leading padding fills the seam beside the disclosure. The
/// pointer can travel between them without crossing an inactive strip.
pub(super) fn session_shell(key: String, t: &Tokens) -> El {
    t.kit.interactive(Level::Session.shell(key, t).gap(0.0))
}

/// A folded session's attention cue: the needs-you shape and count when
/// work waits on a person (never a bare dot beside the total pane count),
/// else the quiet dot for unseen failure or completion.
pub(super) fn session_attention(counts: Counts, t: &Tokens) -> Option<El> {
    if counts.needs_you > 0 {
        return Some(
            el().key("session-attention")
                .mr(t.space.s1)
                .child(attention_count(counts.needs_you, &t.ty, t))
                .transition(motion::fade_on(t.motion.select, t)),
        );
    }
    attention_dot(counts, t)
}
