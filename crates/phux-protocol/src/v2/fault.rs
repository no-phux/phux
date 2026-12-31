//! Why bytes were not a protocol 2 message.

use thiserror::Error;

use super::server::{Failed, Failure, NotKnown, ToClient};
use crate::wire::frame::ErrorCode;

/// How [`Fault::Unknown`] begins. A client knows an older server by it, so it
/// stays as the first 2.0 servers say it.
const NOT_KNOWN: &str = "this build does not know ";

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
    #[error("{}{what} {value}", NOT_KNOWN)]
    Unknown {
        /// What kind of thing.
        what: &'static str,
        /// What it was.
        value: String,
    },
}

impl Fault {
    /// Whether a newer peer could have meant it.
    #[must_use]
    pub const fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown { .. })
    }

    /// Whether the connection can't go on after it.
    ///
    /// What is new, and what is only over a limit, costs the one message it
    /// is in: the frame around it was sound, so the next one is too. That is
    /// what lets a later build know more and send more. Anything else is
    /// damage.
    #[must_use]
    pub const fn ends_connection(&self) -> bool {
        !matches!(self, Self::Unknown { .. } | Self::Long(_))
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

impl Failed {
    /// Whether the server could not read the request because it is older than
    /// who asked: [`Unreadable::answer`] to a [`Fault::Unknown`]. Nothing was
    /// done then.
    #[must_use]
    pub fn is_from_older(&self) -> bool {
        let is_unread = self.code == ErrorCode::Unsupported && self.refusal.is_none();
        is_unread && self.message.starts_with(NOT_KNOWN)
    }
}

/// A message that could not be read, and the request to answer about it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{fault}")]
pub struct Unreadable {
    /// The request it carried, read even when the message itself is unknown,
    /// so whoever waits for an answer gets one.
    pub request_id: Option<u32>,
    /// Its type byte, when that much could be read.
    pub byte: Option<u8>,
    /// What was wrong.
    pub fault: Fault,
}

impl Unreadable {
    /// [`Fault::ends_connection`].
    #[must_use]
    pub const fn ends_connection(&self) -> bool {
        self.fault.ends_connection()
    }

    /// What a server says about it when the connection goes on. `None` when
    /// it does not, and when nobody waits for an answer: a message over a
    /// limit that was no request is only skipped, and written to the log.
    ///
    /// A client that skips one it got treats it as [`super::Change::Missed`].
    #[must_use]
    pub fn answer(&self) -> Option<ToClient> {
        if self.ends_connection() {
            return None;
        }
        let Some(request_id) = self.request_id else {
            let byte = self.byte.filter(|_| self.fault.is_unknown())?;
            return Some(NotKnown { byte }.into());
        };
        let code = match self.fault {
            Fault::Long(_) => ErrorCode::InvalidCommand,
            _ => ErrorCode::Unsupported,
        };
        let failed = Failed {
            request_id: Some(request_id),
            code,
            message: self.fault.to_string(),
            refusal: None,
            outcome: Some(Failure::Refused),
            operation: None,
        };
        Some(failed.into())
    }
}
