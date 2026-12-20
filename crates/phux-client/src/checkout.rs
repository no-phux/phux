//! Headless checkout reads: one `CHECKOUT` round trip on the checkout a
//! Terminal is in (`docs/protocol-files.md#checkout-methods`).
//!
//! Never attaches. The server resolves the checkout from the Terminal's live
//! working directory and answers one typed [`CheckoutAnswer`]; a typed
//! refusal (`not_a_repository`, `git_unavailable`, ...) is an answer, not an
//! error.

use std::path::Path;

use phux_protocol::ResourceId;
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::checkout::{CheckoutAnswer, CheckoutRequest};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::attach::AttachError;
use crate::attach::connection::Connection;

/// `phux_git`'s read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GitOp {
    /// Branch, upstream, and changed files with line counts.
    Status,
    /// One file's patch.
    Diff,
    /// Commits, newest first.
    Log,
    /// Local branches.
    Branches,
    /// The current branch's pull request and checks.
    Pr,
    /// One commit.
    Show,
}

/// Which comparison `phux_git`'s `diff` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GitArea {
    /// The working tree against the index.
    Unstaged,
    /// The index against `HEAD`.
    Staged,
    /// A file not tracked yet.
    Untracked,
}

/// `phux_git`: one read of the checkout a pane is in.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GitRequest {
    /// Target selector: `session`, `session:group`, `session:group.pane`, `@paneid`,
    /// `host/@paneid`, or `.` for the focused session.
    pub target: String,
    /// Which read; the tool description says what each returns.
    pub op: GitOp,
    /// Checkout-relative path: the file for diff, an optional filter for log.
    pub path: Option<String>,
    /// diff only. Default unstaged.
    pub area: Option<GitArea>,
    /// log only. Commits to skip from HEAD.
    pub skip: Option<u32>,
    /// log only. Default 20.
    #[schemars(range(min = 1, max = phux_protocol::checkout::MAX_CHECKOUT_LOG_LIMIT))]
    pub limit: Option<u32>,
    /// show only. A commit id or a 4-64 hex digit prefix.
    pub sha: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// Run `request` on `terminal`'s checkout over a fresh connection.
///
/// # Errors
///
/// Transport failures; [`AttachError::Refused`] when the server predates
/// `CHECKOUT` (or `CHECKOUT_V2`, for `show`), or refuses the command before
/// reading the checkout (no such Terminal, no `INPUT` on it).
pub async fn checkout(
    socket: &Path,
    terminal: &ResourceId,
    request: CheckoutRequest,
) -> Result<CheckoutAnswer, AttachError> {
    let mut conn = Connection::connect(socket).await?;
    let features = conn.server_features_ext();
    let needed = if matches!(request, CheckoutRequest::Show { .. }) {
        ServerFeatureExt::CheckoutV2
    } else {
        ServerFeatureExt::Checkout
    };
    if !features.contains(needed) {
        return Err(AttachError::Refused(format!(
            "this server does not answer checkout methods ({needed:?}); upgrade it"
        )));
    }
    // This fresh connection never subscribes, so nothing interleaves.
    match conn
        .request(1, Command::checkout(terminal.clone(), request))
        .await?
        .into_result_ignoring_interleaved()
    {
        CommandResult::OkWith(CommandValue::Checkout(answer)) => Ok(*answer),
        CommandResult::Error { code, message } => Err(AttachError::refusal(code, message)),
        other => Err(AttachError::Protocol(crate::explain::explain_unexpected(
            "CHECKOUT", &other,
        ))),
    }
}
