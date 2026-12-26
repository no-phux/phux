//! `SEARCH`: which resources, and on which server.

use phux_protocol::ids::{ResourceId, SatelliteHost};
use phux_protocol::kinds::Verb;
use phux_protocol::search::{
    MAX_SEARCH_HITS, MAX_SEARCH_LINE, SearchAt, SearchPage, SearchQuery,
    SearchSkipReason,
};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode};
use phux_terminal_api::actor::{TerminalHandle, TerminalResource as _};

use crate::hub::relay::satellite_route;
use crate::policy::filter::admits_terminal;
use crate::state::{ClientId, ServerState, SharedState};

pub(super) async fn handle_search(
    state: &SharedState,
    client_id: ClientId,
    query: SearchQuery,
) -> CommandResult {
    let host = |id: &ResourceId| satellite_route(id).map(|(host, _)| host);
    let on = query.panes.first().and_then(host);
    if !query.is_valid() || query.panes.iter().any(|id| host(id) != on) {
        return CommandResult::error(
            ErrorCode::InvalidCommand,
            "SEARCH needs a short text on one line, and panes of one server",
        );
    }
    if let Some(host) = on {
        return relay(state, client_id, &host, query).await;
    }
    // Asked for every block, so a grant that ends stops the search.
    let page = crate::runtime::search::page(&query, |place| {
        let id = &query.panes[place];
        state.with(|s| {
            admits_terminal(s, client_id, Verb::Observe, id)
                .then(|| searchable(s, id))
                .flatten()
        })
    })
    .await;
    answer(&page)
}

/// What can be read of `id`; `None` when it is gone.
fn searchable(
    s: &ServerState,
    id: &ResourceId,
) -> Option<Result<TerminalHandle, SearchSkipReason>> {
    let core = s.idspace.resource_from_wire(id)?;
    let terminal = s.resources().handle(core)?.terminal();
    Some(terminal.cloned().map_err(|_| SearchSkipReason::NoText))
}

fn answer(page: &SearchPage) -> CommandResult {
    match serde_json::to_string(page) {
        Ok(json) => CommandResult::OkWith(CommandValue::Json(json)),
        Err(err) => CommandResult::error(ErrorCode::InternalError, err.to_string()),
    }
}

/// Ask `host` about the panes that this client may observe there. Only the
/// hub knows its grant.
async fn relay(
    state: &SharedState,
    client_id: ClientId,
    host: &SatelliteHost,
    query: SearchQuery,
) -> CommandResult {
    let (relay, kept) = state.with(|s| {
        let kept: Vec<usize> = (0..query.panes.len())
            .filter(|place| admits_terminal(s, client_id, Verb::Observe, &query.panes[*place]))
            .collect();
        (s.federation().relay(host), kept)
    });
    // First, as the next refusal names a computer.
    let Some(query) = narrowed(query, &kept) else {
        return answer(&SearchPage::default());
    };
    let Some(relay) = relay else {
        return CommandResult::error(
            ErrorCode::UnsupportedSatelliteRoute,
            format!("no satellite route to {host}"),
        );
    };
    let asked = (query.limit, query.after.map_or(0, |at| at.pane));
    match relay.command(Command::Search { query }).await {
        CommandResult::OkWith(CommandValue::Json(json)) => {
            let page = widened(&json, &kept, asked);
            page.map_or_else(|| not_an_answer(host), |page| answer(&page))
        }
        refusal => refusal,
    }
}

fn not_an_answer(host: &SatelliteHost) -> CommandResult {
    CommandResult::error(
        ErrorCode::InternalError,
        format!("{host} gave an answer that is not one to SEARCH"),
    )
}

/// `query` about the `kept` panes alone, by their ids on their own server;
/// `None` when none is left to look through.
fn narrowed(query: SearchQuery, kept: &[usize]) -> Option<SearchQuery> {
    let after = match query.after {
        Some(at) => {
            let place = kept.partition_point(|place| *place < usize::from(at.pane));
            let same = *kept.get(place)? == usize::from(at.pane);
            Some(SearchAt {
                pane: u16::try_from(place).ok()?,
                ..if same { at } else { SearchAt::default() }
            })
        }
        None => None,
    };
    let panes: Vec<ResourceId> = kept
        .iter()
        .filter_map(|place| satellite_route(&query.panes[*place]))
        .map(|(_, id)| ResourceId::local(id))
        .collect();
    (!panes.is_empty()).then_some(SearchQuery {
        panes,
        after,
        ..query
    })
}

/// A satellite's answer about the `kept` panes, by their places in the
/// client's query; `None` when it breaks a bound.
fn widened(json: &str, kept: &[usize], (limit, from): (u16, u16)) -> Option<SearchPage> {
    let mut page: SearchPage = serde_json::from_str(json).ok()?;
    let limit = usize::from(limit.clamp(1, MAX_SEARCH_HITS));
    let place = |pane: u16| u16::try_from(*kept.get(usize::from(pane))?).ok();
    if page.hits.len() > limit {
        return None;
    }
    for hit in &mut page.hits {
        if !is_a_line(&hit.text) || !hit.text.is_char_boundary(usize::from(hit.at)) {
            return None;
        }
        hit.pane = place(hit.pane)?;
    }
    if let Some(next) = &mut page.next {
        if next.pane < from {
            return None;
        }
        next.pane = place(next.pane)?;
    }
    if page.skipped.len() > kept.len() {
        return None;
    }
    for skip in &mut page.skipped {
        skip.pane = place(skip.pane)?;
    }
    Some(page)
}

fn is_a_line(text: &str) -> bool {
    text.len() <= MAX_SEARCH_LINE && !text.contains(char::is_control)
}

#[cfg(test)]
mod tests;
