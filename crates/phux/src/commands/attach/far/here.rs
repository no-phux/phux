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
    #[cfg(feature = "line2")]
    if let Some(found) = crate::commands::two::names(text, socket)
        .await
        .map_err(|why| why.err.message)?
    {
        return Ok(found);
    }
    let selector = selector::parse(text).map_err(|why| why.to_string())?;
    let mut conn = match Connection::connect(socket).await {
        Ok(conn) => conn,
        // Nothing runs here, so nothing here has that name.
        Err(why) if why.is_no_server() => return Ok(false),
        Err(why) => return Err(why.to_string()),
    };
    // Also the sessions that nothing runs in.
    let stored = org::fetch(&mut conn, OrgFilter::All, 1)
        .await
        .map_err(|why| why.to_string())?;
    if let Selector::Session(name) | Selector::Group(name, _) | Selector::Pane(name, ..) = &selector
        && stored.session_named(name).is_some()
    {
        return Ok(true);
    }
    let (snapshot, seen) = state::get_state_on(&mut conn)
        .await
        .map_err(|why| why.to_string())?
        .into_parts();
    match state::resolve_targets_on(&mut conn, &selector, &snapshot).await {
        // It may be the label of a pane on a linked computer that is not seen.
        Ok(panes) if panes.is_empty() && !seen.is_complete() => Err(seen.notices().join("; ")),
        Ok(panes) => Ok(!panes.is_empty()),
        Err(AgentResolveError::LayoutUnread { message, .. }) => Err(message),
        // More than one pane has the label.
        Err(_) => Ok(true),
    }
}
