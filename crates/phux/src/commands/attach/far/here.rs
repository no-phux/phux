//! Whether a name that could be another computer's is one of this computer.

use std::path::Path;

use phux_client::attach::connection::Connection;
use phux_client::org;
use phux_client::selector::{self, AgentResolveError, Selector};
use phux_client::state;
use phux_protocol::wire::frame::OrgFilter;

use crate::commands::json_err::{Refusal, codes};
use crate::exit_codes::EXIT_FAILURE;

/// Whether `there` is a pane's number, which no name on this computer is.
pub(super) fn is_number(there: &str) -> bool {
    matches!(
        selector::parse(there),
        Ok(Selector::ResourceId(_) | Selector::SatelliteResourceId { .. })
    )
}

/// Whether a session, a tab or a label of this computer is called `text`. A
/// server that is there and does not answer has not said no.
pub(super) fn fits_here(text: &str, computer: &str, socket: &Path) -> Result<bool, Refusal> {
    let looked = crate::commands::build_cli_runtime()
        .map_err(|why| why.to_string())
        .and_then(|rt| rt.block_on(names_here(text, socket)));
    looked.map_err(|why| {
        Refusal::new(
            codes::TRANSPORT,
            format!("'{text}' may be a name on this computer, and its server does not say: {why}"),
            format!("name a pane on '{computer}' by its number, {computer}/@N"),
            EXIT_FAILURE,
        )
    })
}

async fn names_here(text: &str, socket: &Path) -> Result<bool, String> {
    let there = crate::commands::two::names(text, socket).await;
    there.map_err(|why| why.err.message)
}
