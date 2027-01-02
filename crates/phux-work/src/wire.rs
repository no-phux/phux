//! Keeper exchange: one JSON request line in, one JSON response line out,
//! per connection. This is a private interface between a phux binary and
//! the keeper it started; a request from another
//! build is answered with [`Fault::Stale`] and the keeper exits.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::coord::{
    AckMail, Claim, ClaimFilter, ClaimOutcome, Mail, ReadMail, ReleaseClaim, ReleaseMail,
    RenewClaim, SendMail, Sent, SettleMail, TakeClaim, WaitMail,
};
use crate::error::Error;

/// Keeper compatibility includes a semantic epoch, even during development
/// within one package version. Bump the epoch for incompatible request or
/// mutation semantics; otherwise an already-running keeper could retain them.
pub(crate) const BUILD: &str = concat!(env!("CARGO_PKG_VERSION"), "/keeper-9");

/// Longest request or response line, in bytes.
pub(crate) const MAX_LINE: u64 = 1 << 20;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Envelope<R = Request> {
    pub(crate) build: String,
    pub(crate) request: R,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(crate) enum Request {
    SendMail(SendMail),
    ReadMail(ReadMail),
    AckMail(AckMail),
    /// Answered with [`Response::Mail`], possibly after the keeper parks it.
    WaitMail(WaitMail),
    WaitLeasedMail {
        wait: WaitMail,
        receipt: crate::id::OperationId,
    },
    /// Answered with [`Response::Released`].
    ReleaseMail(ReleaseMail),
    SettleMail(SettleMail),
    TakeClaim(TakeClaim),
    RenewClaim(RenewClaim),
    ReleaseClaim(ReleaseClaim),
    Claims(ClaimFilter),
}

impl Request {
    /// How long the keeper may hold this open, when it is a wait.
    pub(crate) const fn waits(&self) -> Option<Duration> {
        match self {
            Self::WaitMail(wait) | Self::WaitLeasedMail { wait, .. } => {
                Some(Duration::from_millis(wait.timeout_ms))
            }
            _ => None,
        }
    }

    /// Asked again after `waited`, a wait has only the rest of its time.
    pub(crate) fn has_waited(&mut self, waited: Duration) {
        if let Self::WaitMail(wait) | Self::WaitLeasedMail { wait, .. } = self {
            let waited = u64::try_from(waited.as_millis()).unwrap_or(u64::MAX);
            wait.timeout_ms = wait.timeout_ms.saturating_sub(waited);
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "result", content = "value", rename_all = "snake_case")]
pub(crate) enum Response {
    Sent(Sent),
    Mail(Vec<Mail>),
    Acked(Mail),
    ClaimOutcome(ClaimOutcome),
    Released(u64),
    Claims(Vec<Claim>),
    Fault(Fault),
}

/// An [`Error`] as it crosses the socket. Store-internal failures travel as
/// their message; everything a caller branches on keeps its fields.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Fault {
    OperationConflict {
        operation_id: String,
    },
    UnsupportedSchema {
        found: i64,
        supported: i64,
    },
    InvalidOperationId {
        text: String,
    },
    InvalidText {
        field: String,
        reason: String,
    },
    NoMail {
        id: String,
        reader: String,
    },
    NoClaim {
        fence: u64,
    },
    NotJoined {
        address: String,
    },
    Busy,
    Stale {
        keeper: String,
    },
    BadRequest {
        message: String,
        /// Absent only in legacy keepers that decode the payload before the header.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keeper: Option<String>,
    },
    Store {
        message: String,
    },
}

impl From<Error> for Fault {
    fn from(err: Error) -> Self {
        match err {
            Error::OperationConflict { operation_id } => Self::OperationConflict { operation_id },
            Error::UnsupportedSchema { found, supported } => {
                Self::UnsupportedSchema { found, supported }
            }
            Error::InvalidOperationId(text) => Self::InvalidOperationId { text },
            Error::InvalidText { field, reason } => Self::InvalidText { field, reason },
            Error::NoMail { id, reader } => Self::NoMail { id, reader },
            Error::NoClaim { fence } => Self::NoClaim { fence },
            Error::NotJoined { address } => Self::NotJoined { address },
            Error::Busy => Self::Busy,
            Error::OtherBuild { keeper } => Self::Stale { keeper },
            #[cfg(feature = "store")]
            Error::Sqlite(_) => Self::Store {
                message: err.to_string(),
            },
            other @ (Error::Io(_)
            | Error::Json(_)
            | Error::Random(_)
            | Error::Corrupt(_)
            | Error::Keeper(_)
            | Error::NotAsked(_)
            | Error::HubLost(_)
            | Error::Store(_)) => Self::Store {
                message: other.to_string(),
            },
        }
    }
}

impl From<Fault> for Error {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::OperationConflict { operation_id } => Self::OperationConflict { operation_id },
            Fault::UnsupportedSchema { found, supported } => {
                Self::UnsupportedSchema { found, supported }
            }
            Fault::InvalidOperationId { text } => Self::InvalidOperationId(text),
            Fault::InvalidText { field, reason } => Self::InvalidText { field, reason },
            Fault::NoMail { id, reader } => Self::NoMail { id, reader },
            Fault::NoClaim { fence } => Self::NoClaim { fence },
            Fault::NotJoined { address } => Self::NotJoined { address },
            Fault::Busy => Self::Busy,
            Fault::Stale { keeper } => Self::OtherBuild { keeper },
            Fault::BadRequest { message, .. } => Self::Keeper(message),
            Fault::Store { message } => Self::Store(message),
        }
    }
}
