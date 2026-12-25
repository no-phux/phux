use phux_client::agent::document::{
    AgentClearDocument, AgentSetDocument, AgentSetRequest, AgentTargetRequest,
};
use phux_client::agent_meta::{AgentAttention, AgentMetaState, AgentRecord};
use phux_client::attach::connection::Connection;
use phux_client::selector::{Selector, format_terminal_id};
use phux_protocol::ids::ResourceId;
use serde_json::{Value, json};

use super::reads::own_or_focused;
use crate::cli_tools::{typed_args, typed_schema};
use crate::tools::{ToolError, parse_selector, resolve_one, socket_arg};

// -----------------------------------------------------------------------------
// set / clear — the declared record.
// -----------------------------------------------------------------------------

pub(super) fn set_schema() -> Value {
    typed_schema::<AgentSetRequest>(
        "phux_agent_set",
        "Declare a pane's agent identity by writing its phux.agent/v1 L3 record. Only `name` is \
         required; without `kind` the pane keeps its current kind. A declared `state` OUTRANKS \
         the server's detector for the record's lifetime, so declare one only when the caller \
         genuinely knows better than the detector does.",
    )
}

pub(super) fn clear_schema() -> Value {
    typed_schema::<AgentTargetRequest>(
        "phux_agent_clear",
        "Delete a pane's declared phux.agent/v1 record. The pane's state reverts to whatever the \
         server's detector projects; anything waiting on that agent sees a departure, not a \
         completion.",
    )
}

/// `phux_agent_set` — write the whole `phux.agent/v1` record (last writer
/// wins) and return it as the server confirmed it, in-process.
pub(super) async fn set(args: &Value) -> Result<Value, ToolError> {
    let request = typed_args::<AgentSetRequest>(args)?;
    let socket = socket_arg(args)?;
    let record = declared_record(&request)?;
    let (mut conn, pane) = target_pane(&socket, request.target.as_deref()).await?;
    // The trailing GET inside `set_record` is load-bearing: SET_METADATA has
    // no reply frame, so the confirmed value is what the server read back.
    let (answer, _) = phux_client::agent_record::set_record(&mut conn, 100, &pane, &record).await?;
    drop(conn);
    match answer {
        Ok(Some(confirmed)) => Ok(json!(AgentSetDocument::new(
            format_terminal_id(&pane),
            &confirmed
        ))),
        Ok(None) => Err(ToolError::new("agent record did not persist")),
        Err(refusal) => Err(ToolError::new(format!(
            "agent record could not be confirmed: {refusal}"
        ))),
    }
}

/// The record `set` declares, validated the way `phux agent set` validates
/// its flags.
fn declared_record(request: &AgentSetRequest) -> Result<AgentRecord, ToolError> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err(ToolError::new("`name` must not be empty"));
    }
    Ok(AgentRecord {
        name: name.to_owned(),
        kind: request.kind.clone(),
        state: request.state.clone().map_or_default(AgentMetaState::from),
        attention: request.attention.clone().map(AgentAttention::from),
        session: request.session.clone(),
    })
}

/// `phux_agent_clear` — delete the record and confirm it is gone.
pub(super) async fn clear(args: &Value) -> Result<Value, ToolError> {
    let request = typed_args::<AgentTargetRequest>(args)?;
    let socket = socket_arg(args)?;
    let (mut conn, pane) = target_pane(&socket, request.target.as_deref()).await?;
    let (answer, _) = phux_client::agent_record::clear_record(&mut conn, 100, &pane).await?;
    drop(conn);
    match answer {
        Ok(None) => Ok(json!(AgentClearDocument::new(format_terminal_id(&pane)))),
        Ok(Some(_)) => Err(ToolError::new("agent record was not cleared")),
        Err(refusal) => Err(ToolError::new(format!(
            "agent clear could not be confirmed: {refusal}"
        ))),
    }
}

/// Connect and resolve the optional `target` (the own pane when absent)
/// against that connection's own snapshot, as `phux agent set` / `clear` do.
async fn target_pane(
    socket: &std::path::Path,
    target: Option<&str>,
) -> Result<(Connection, ResourceId), ToolError> {
    let selector = target
        .map(parse_selector)
        .transpose()?
        .unwrap_or(Selector::Current);
    let selector = own_or_focused(selector, socket)?;
    let mut conn = Connection::connect(socket).await?;
    let view = phux_client::state::get_state_on(&mut conn).await?;
    let pane = resolve_one(socket, &selector, &view).await?;
    Ok((conn, pane))
}
