//! The terminal block's methods, `com.superlogical.terminal.<method>`.

use phux_client::agent_meta::{
    PaneOccupantRecord, RESOURCE_PANE_OCCUPANT_KEY, parse_pane_occupant,
};
use phux_client::attach::AttachError;
use phux_client::snapshot::{ROW_WINDOW_ALL, ScreenState};
use phux_protocol::ids::ResourceId;
use phux_protocol::input::InputEvent;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, Scope};
use phux_protocol::wire::info::ResourceInfo;
use serde_json::{Value, json};

use crate::host::{ApiError, Args};
use crate::rex::terminal::{Foreground, PREFIX, Reading, events_of, process};
use crate::rex::{args, dirs};

use super::conn::{Ctx, find_block};

/// Runs block method `method` (without [`PREFIX`]).
pub(super) async fn call(ctx: &mut Ctx, method: &str, args: Args) -> Result<Value, ApiError> {
    let args = args::flatten(args);
    let block = block(ctx, &args).await?;
    match method {
        "write" => write(ctx, &block.id, &args).await,
        "format" => format(ctx, &block.id, &args).await,
        "process" => {
            let occupant = occupant(ctx, &block.id).await?;
            let foreground = occupant.map(|occupant| Foreground {
                name: occupant.foreground,
                is_pane_shell: occupant.is_pane_shell,
            });
            let exit = block.exit.as_ref();
            let exit = exit.map(|exit| exit.exit_status.unwrap_or(-1));
            Ok(process(foreground, block.cwd, exit))
        }
        "pwd" => Ok(block
            .cwd
            .as_ref()
            .map_or_else(|| json!({}), |pwd| json!({ "pwd": pwd }))),
        "title" => Ok(json!({ "title": block.program_title.clone().unwrap_or_default() })),
        "size" => Ok(json!({ "columns": block.cols, "rows": block.rows })),
        "list_dir" => dirs::list_dir(block.cwd.as_deref(), &args),
        "program_status" => Ok(json!({ "records": [] })),
        _ => Err(ApiError::unsupported(&format!("{PREFIX}{method}"))),
    }
}

/// The block `args.block_id` names.
async fn block(ctx: &mut Ctx, args: &Args) -> Result<ResourceInfo, ApiError> {
    let id = args::required(args, "block_id")?;
    let snapshot = ctx.snapshot().await?;
    find_block(&snapshot, id).cloned()
}

/// `write`: `data` as if typed, escape sequences included.
async fn write(ctx: &mut Ctx, id: &ResourceId, args: &Args) -> Result<Value, ApiError> {
    let data =
        args::text(args, "data")?.ok_or_else(|| ApiError::bad_request("data is required"))?;
    type_text(ctx, id, data).await?;
    Ok(json!({ "bytes_written": data.len() }))
}

/// Types `text` into a Terminal through the parser the interactive client
/// uses.
pub(super) async fn type_text(ctx: &mut Ctx, id: &ResourceId, text: &str) -> Result<(), ApiError> {
    let result = route(ctx.conn().await?, id, events_of(text)).await;
    ctx.settle(result)
}

/// Delivers each input event, in order.
async fn route(
    conn: &mut phux_client::attach::connection::Connection,
    id: &ResourceId,
    events: Vec<InputEvent>,
) -> Result<(), AttachError> {
    for (request_id, event) in (1..).zip(events) {
        let command = Command::RouteInput {
            terminal_id: id.clone(),
            event,
        };
        match conn
            .request(request_id, command)
            .await?
            .into_result_ignoring_interleaved()
        {
            CommandResult::Ok => {}
            CommandResult::Error { code, message } => {
                return Err(AttachError::refusal(code, message));
            }
            other => return Err(unexpected("ROUTE_INPUT", &other)),
        }
    }
    Ok(())
}

fn unexpected(what: &str, result: &CommandResult) -> AttachError {
    AttachError::Protocol(phux_client::explain::explain_unexpected(what, result))
}

async fn format(ctx: &mut Ctx, id: &ResourceId, args: &Args) -> Result<Value, ApiError> {
    let reading = Reading::of(args)?;
    let result = read_screen(ctx.conn().await?, id, reading.wire()).await;
    reading.answer(ctx.settle(result)?)
}

async fn read_screen(
    conn: &mut phux_client::attach::connection::Connection,
    id: &ResourceId,
    format: u8,
) -> Result<ScreenState, AttachError> {
    let command = Command::GetScreen {
        terminal_id: id.clone(),
        request_scrollback: Some(ROW_WINDOW_ALL),
        cells: false,
        format,
    };
    match conn
        .request(1, command)
        .await?
        .into_result_ignoring_interleaved()
    {
        CommandResult::OkWith(CommandValue::Json(json)) => serde_json::from_str(&json)
            .map_err(|err| AttachError::Protocol(format!("malformed GET_SCREEN JSON: {err}"))),
        CommandResult::Error { code, message } => Err(AttachError::refusal(code, message)),
        other => Err(unexpected("GET_SCREEN", &other)),
    }
}

/// The detector's occupant record for a Terminal, read once.
pub(super) async fn occupant(
    ctx: &mut Ctx,
    id: &ResourceId,
) -> Result<Option<PaneOccupantRecord>, ApiError> {
    let reply = ctx
        .conn()
        .await?
        .request_metadata(
            1,
            Scope::Resource(id.clone()),
            RESOURCE_PANE_OCCUPANT_KEY.to_owned(),
        )
        .await;
    let (answer, _) = ctx.settle(reply)?.into_parts();
    Ok(answer
        .ok()
        .flatten()
        .and_then(|bytes| parse_pane_occupant(&bytes)))
}
