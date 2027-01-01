//! `phux agent session open|close`, `phux agent emit`, `phux agent log`:
//! the CLI over the `AgentSession` resource
//! (`docs/agents.md#agents-without-an-integration`).
//!
//! Thin surfaces over [`phux_client::agent_session`], gated on the server's
//! `RESOURCE_KINDS` bit. `open` takes the parent pane; `close`, `emit`, and
//! `log` take the session (its own id, a pane's unique live child, or
//! `%name`).
//!
//! Exit codes: `open` and `close` spend `3` on a miss against a partial
//! fleet view, as `set`/`clear` do; `emit` and `log` keep `1` for a miss.
//! Every refusal with nothing written or read is `2`.

use std::io::Read as _;
use std::path::Path;
use std::process::ExitCode;

use phux_client::agent_session::{self, AgentSessionError};

use crate::commands::json_err;
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

mod report;
pub(crate) use report::{read_data, report_session_error};

/// `phux agent session <open|close>`.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum SessionAction {
    /// Open an agent session bound to a pane
    ///
    /// Spawns an `AgentSession` resource whose parent is the pane
    /// TARGET resolves to: the event log the agent's harness appends to
    /// with `phux agent emit` and `phux agent log` reads. Closing the pane
    /// closes the session; closing the session never touches the pane. The
    /// server does not deduplicate: a pane that already has a live session
    /// gets a second one. Refused with `unsupported_server` on a server
    /// that does not advertise `RESOURCE_KINDS`.
    Open {
        /// The parent pane: a selector resolving to one pane (`@N`,
        /// `%name`, `session:tab.pane`).
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Agent provider slug, e.g. `claude`.
        #[usage(long, value_name = "P")]
        provider: String,
        /// The provider's own opaque session id, when it has one.
        #[usage(long, value_name = "ID")]
        native_id: Option<String>,
        /// The conversation that the first message begins, as JSON.
        ///
        /// For an agent that has none yet: `{"id","directory","agent",
        /// "model":{"provider","id","variant"}}`. A client can say the first
        /// thing then. The first record says that the conversation has begun,
        /// and its `id` is the session's native id from there on.
        #[usage(long, value_name = "JSON", conflicts("--native-id"))]
        fresh: Option<String>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Close a pane's agent session; the pane is untouched
    ///
    /// TARGET is the session (`@N`), the pane hosting it, or `%name`.
    /// Prints `@N<TAB>closed`.
    Close {
        /// The session: its resource id, the pane hosting it, or `%name`.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}

#[cfg(test)]
mod tests;
