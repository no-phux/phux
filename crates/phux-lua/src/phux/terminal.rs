//! The terminal block's methods, `com.superlogical.terminal.<method>`.

use base64::Engine as _;
use phux_client::agent_meta::{
    PaneOccupantRecord, RESOURCE_PANE_OCCUPANT_KEY, parse_pane_occupant,
};
use phux_client::attach::AttachError;
use phux_client::attach::input::StdinParser;
use phux_client::snapshot::{
    ROW_WINDOW_ALL, SCREEN_FORMAT_HTML, SCREEN_FORMAT_NONE, SCREEN_FORMAT_UNWRAP, SCREEN_FORMAT_VT,
    ScreenState,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::input::InputEvent;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, Scope};
use phux_protocol::wire::info::ResourceInfo;
use serde_json::{Map, Value, json};

use crate::host::{ApiError, Args};

use super::conn::{Ctx, find_block};
use super::{args, dirs};

/// The prefix of a terminal block method.
pub(super) const PREFIX: &str = "com.superlogical.terminal.";

/// Runs block method `method` (without [`PREFIX`]).
pub(super) async fn call(ctx: &mut Ctx, method: &str, args: Args) -> Result<Value, ApiError> {
    let args = args::flatten(args);
    let block = block(ctx, &args).await?;
    match method {
        "write" => write(ctx, &block.id, &args).await,
        "format" => format(ctx, &block.id, &args).await,
        "process" => process(ctx, &block).await,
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
/// uses, so `\r` is Enter and escape sequences are keys.
pub(super) async fn type_text(ctx: &mut Ctx, id: &ResourceId, text: &str) -> Result<(), ApiError> {
    let mut parser = StdinParser::default();
    let mut events = parser.feed(text.as_bytes());
    events.extend(parser.flush());
    let result = route(ctx.conn().await?, id, events).await;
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

/// A `format` request's rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Html,
    Vt,
}

impl Format {
    fn parse(word: Option<&str>) -> Result<Self, ApiError> {
        match word {
            None | Some("text" | "plain") => Ok(Self::Text),
            Some("html") => Ok(Self::Html),
            Some("vt") => Ok(Self::Vt),
            Some(other) => Err(ApiError::bad_request(format!(
                "unknown format {other:?}, want \"text\", \"html\", or \"vt\""
            ))),
        }
    }

    const fn wire(self, unwrap: bool) -> u8 {
        let base = match self {
            Self::Text => return SCREEN_FORMAT_NONE,
            Self::Html => SCREEN_FORMAT_HTML,
            Self::Vt => SCREEN_FORMAT_VT,
        };
        if unwrap {
            base | SCREEN_FORMAT_UNWRAP
        } else {
            base
        }
    }
}

/// `format`: the screen and its scrollback. phux trims every line, so
/// `trim` changes nothing; the `extra_*` options are not offered.
async fn format(ctx: &mut Ctx, id: &ResourceId, args: &Args) -> Result<Value, ApiError> {
    let format = Format::parse(args::optional(args, "format")?)?;
    let unwrap = args::flag(args, "unwrap")?;
    let max_bytes = args::integer(args, "max_bytes")?.unwrap_or(0);
    if max_bytes < 0 {
        return Err(ApiError::bad_request("max_bytes must not be negative"));
    }
    let result = read_screen(ctx.conn().await?, id, format.wire(unwrap)).await;
    let screen = ctx.settle(result)?;
    let content = render(screen, format, unwrap)?;
    Ok(limit(
        content,
        usize::try_from(max_bytes).unwrap_or(usize::MAX),
    ))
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

/// The capture as `format` asks.
fn render(screen: ScreenState, format: Format, unwrap: bool) -> Result<String, ApiError> {
    if format == Format::Text {
        let screen = phux_client::snapshot::project(screen, unwrap, None);
        let mut lines = screen.scrollback;
        lines.extend(screen.lines);
        return Ok(lines.join("\n"));
    }
    let rendered = screen.rendered.ok_or_else(|| {
        ApiError::unsupported(&format!(
            "this format ({})",
            screen
                .rendered_error
                .unwrap_or_else(|| "no rendering".to_owned())
        ))
    })?;
    if format == Format::Html {
        return Ok(rendered.data);
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(rendered.data)
        .map_err(|err| ApiError::new("internal", format!("malformed VT capture: {err}")))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `content`, cut to `max_bytes` when that is set. phux has no `blob_read`
/// for the rest, so a cut reply has `eof` false and no `id`.
fn limit(mut content: String, max_bytes: usize) -> Value {
    if max_bytes == 0 {
        return json!({ "content": content });
    }
    let total = content.len();
    let mut end = max_bytes.min(total);
    while !content.is_char_boundary(end) {
        end -= 1;
    }
    content.truncate(end);
    json!({ "content": content, "total": total, "eof": end == total })
}

/// `process`: the foreground process's name, from phux's occupant record,
/// and the pane's working directory. phux knows no pids or users.
async fn process(ctx: &mut Ctx, block: &ResourceInfo) -> Result<Value, ApiError> {
    let occupant = occupant(ctx, &block.id).await?;
    let mut out = Map::new();
    out.insert("last_exit".into(), last_exit(block));
    if let Some(occupant) = occupant {
        let mut foreground = Map::new();
        foreground.insert("name".into(), occupant.foreground.clone().into());
        if let Some(cwd) = &block.cwd {
            foreground.insert("cwd".into(), cwd.clone().into());
        }
        if occupant.is_pane_shell {
            out.insert("child".into(), Value::Object(foreground.clone()));
        }
        out.insert("foreground".into(), Value::Object(foreground));
    }
    if let Some(home) = std::env::var_os("HOME") {
        out.insert("home".into(), home.to_string_lossy().into_owned().into());
    }
    Ok(Value::Object(out))
}

/// How the block's program exited, `null` while it runs.
fn last_exit(block: &ResourceInfo) -> Value {
    let Some(exit) = &block.exit else {
        return Value::Null;
    };
    let code = exit.exit_status.unwrap_or(-1);
    if code == 0 {
        json!({ "exit_code": 0 })
    } else {
        json!({ "exit_code": code, "error": format!("exit status {code}") })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_parse_with_plain_as_text() {
        assert_eq!(Format::parse(None), Ok(Format::Text));
        assert_eq!(Format::parse(Some("plain")), Ok(Format::Text));
        assert_eq!(Format::parse(Some("vt")), Ok(Format::Vt));
        assert!(Format::parse(Some("pdf")).is_err());
        assert_eq!(Format::Text.wire(true), SCREEN_FORMAT_NONE);
        assert_eq!(
            Format::Html.wire(true),
            SCREEN_FORMAT_HTML | SCREEN_FORMAT_UNWRAP
        );
    }

    #[test]
    fn limit_cuts_on_a_character_boundary() {
        assert_eq!(limit("héllo".into(), 0), json!({"content": "héllo"}));
        assert_eq!(
            limit("héllo".into(), 2),
            json!({"content": "h", "total": 6, "eof": false})
        );
        assert_eq!(
            limit("hi".into(), 10),
            json!({"content": "hi", "total": 2, "eof": true})
        );
    }

    #[test]
    fn a_text_capture_is_scrollback_then_screen() {
        let screen = ScreenState {
            lines: vec!["$ ls".into(), String::new()],
            scrollback: vec!["old".into()],
            ..ScreenState::default()
        };
        assert_eq!(
            render(screen, Format::Text, false),
            Ok("old\n$ ls\n".into())
        );
    }
}
