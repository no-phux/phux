//! Why bytes were not a protocol 2 message.

use thiserror::Error;

/// Why something could not be read or written.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Fault {
    /// The bytes end inside `0`.
    #[error("{0} ends too early")]
    Short(&'static str),
    /// `0` is longer than the protocol allows.
    #[error("{0} is too long")]
    Long(&'static str),
    /// A required field is absent.
    #[error("{message} has no {field}")]
    Missing {
        /// The message.
        message: &'static str,
        /// The field.
        field: &'static str,
    },
    /// A known thing has a value it can never have.
    #[error("{what} is damaged: {why}")]
    Damaged {
        /// What.
        what: &'static str,
        /// Why.
        why: String,
    },
    /// Something this build does not know: newer, not broken.
    #[error("this build does not know {what} {value}")]
    Unknown {
        /// What kind of thing.
        what: &'static str,
        /// What it was.
        value: String,
    },
}

impl Fault {
    /// Whether a newer peer could have meant it. The receiver then answers
    /// `UNSUPPORTED` and keeps the connection. Anything else is damage, and
    /// the connection ends.
    #[must_use]
    pub const fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown { .. })
    }

    pub(super) fn damaged(what: &'static str, why: impl Into<String>) -> Self {
        Self::Damaged {
            what,
            why: short(why.into()),
        }
    }

    pub(super) fn unknown(what: &'static str, value: impl std::fmt::Display) -> Self {
        Self::Unknown {
            what,
            value: short(value.to_string()),
        }
    }
}

/// Most bytes an error says about what was sent. The sender chose them, and
/// they go into logs and answers.
const MAX_SAID: usize = 200;

fn short(mut text: String) -> String {
    if text.len() > MAX_SAID {
        let end = (0..=MAX_SAID).rev().find(|at| text.is_char_boundary(*at));
        text.truncate(end.unwrap_or(0));
        text.push_str("...");
    }
    text
}

/// A message that could not be read, and the request to answer about it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{fault}")]
pub struct Unreadable {
    /// The request it carried, read even when the message itself is unknown,
    /// so whoever waits for an answer gets one.
    pub request_id: Option<u32>,
    /// What was wrong.
    pub fault: Fault,
}
