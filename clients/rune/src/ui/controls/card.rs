//! The one grouped card: an opaque raised face that holds a small group
//! beside other content (a dock, a row).

use rune::{El, col};

use crate::ui::tokens::{Paint, Tokens};

/// An empty card: a column on `layer.raised`, with continuous
/// corners and no edge. The caller sets its width, gap and children.
pub(crate) fn card(t: &Tokens) -> El {
    col()
        .padding(t.space.s3)
        .radius(t.radius.md)
        .continuous_corners()
        .fill(t.roles.layer.raised.paint())
}
