//! The form a window takes, and what its tokens answer for it.

use super::Tokens;

/// The form a window takes: a desktop's, pointed at, or a phone's, touched.
/// It owns the phone's type roles ([`Tokens::phone`], [`Tokens::bar`]) and
/// the least a press may be ([`Tokens::touch_min`]), so a view drawn on
/// either form sizes from its tokens alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Form {
    Desktop,
    Phone,
}

impl Tokens {
    /// Whether these tokens style a phone: touched, not pointed at.
    pub(crate) fn touch(&self) -> bool {
        self.form == Form::Phone
    }

    /// The least a press may be: a fingertip on a phone; under a pointer,
    /// no floor beyond what the control draws.
    pub(crate) fn touch_min(&self) -> f32 {
        if self.touch() {
            self.space.touch_min
        } else {
            0.0
        }
    }
}
