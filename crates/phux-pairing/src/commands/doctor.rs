//! The checks of `phux doctor` that look at what only the edge knows: the
//! certificates, who may come in, and whether somebody gets here.

use std::fmt::Display;

mod browser_cert;
mod credentials;
mod reach;
mod remote_cert;

pub use browser_cert::check_browser_cert;
pub use credentials::{check_token_store, check_workload_authority};
pub use reach::{WssOffer, check_remote_reachable};
pub use remote_cert::{check_remote_cert, check_remote_cert_chain};

/// The outcome of one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Verified working.
    Pass,
    /// Could not be verified, or is inapplicable right now. Not a failure,
    /// and deliberately not a pass either.
    Warn,
    /// Verified broken.
    Fail,
}

impl Status {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

/// One line of the report.
#[derive(Debug, Clone)]
pub struct Check {
    /// Short stable identifier, usable as a grep target and a JSON key.
    pub name: &'static str,
    pub status: Status,
    /// One line: what was found, and where.
    pub detail: String,
    /// What to do about it. Only set when there is something to do.
    pub hint: Option<String>,
}

impl Check {
    pub fn pass(name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            name,
            status: Status::Pass,
            detail: detail.into(),
            hint: None,
        }
    }

    pub fn warn(name: &'static str, detail: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            name,
            status: Status::Warn,
            detail: detail.into(),
            hint: Some(hint.into()),
        }
    }

    pub fn fail(name: &'static str, detail: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            name,
            status: Status::Fail,
            detail: detail.into(),
            hint: Some(hint.into()),
        }
    }
}

/// `n` and the noun that agrees with it: `1 session`, `2 sessions`.
#[must_use]
pub fn count<N>(n: N, one: &str, many: &str) -> String
where
    N: Copy + Display + PartialEq + From<u8>,
{
    if n == N::from(1) {
        format!("{n} {one}")
    } else {
        format!("{n} {many}")
    }
}
