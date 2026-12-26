//! What Rex asks of a terminal.

use phux_client::blocks::Sending;
use phux_client::snapshot::{ROW_WINDOW_ALL, ScreenState};
use phux_client_core::blocks::Live;
use phux_core::block::{Block, BlockKey, Open, Outcome};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Act;
use phux_protocol::v2::terminal::{
    Detail, EVENTS, GET_SCREEN, SCREEN_JSON, ScreenAsked, events_bytes,
};
use serde_json::{Value, json};

use super::line::{Line, Which, internal};
use super::view::is_terminal;
use crate::host::{ApiError, Args};
use crate::rex::terminal::{Foreground, PREFIX, Reading, events_of, process};
use crate::rex::{args, dirs};

/// Runs a terminal's method, without [`PREFIX`].
pub(super) async fn call(line: &mut Line, method: &str, args: Args) -> Result<Value, ApiError> {
    let args = args::flatten(args);
    let id = args::required(&args, "block_id")?;
    line.watch(Which::Holding(id)).await?;
    let key = line.block(id)?;
    let (block, now) = line.terminal(key)?;
    let status = now.status.as_ref();
    let cwd = status.and_then(|status| status.directory.clone());
    match method {
        "write" => {
            let data = args::text(&args, "data")?;
            let data = data.ok_or_else(|| ApiError::bad_request("data is required"))?;
            let to = line.reference(key)?;
            line.type_text(to, data).await?;
            Ok(json!({ "bytes_written": data.len() }))
        }
        "format" => format(line, key, &args).await,
        "process" => {
            let exit = exit_code(block);
            Ok(process(line.foreground(key).await?, cwd, exit))
        }
        "pwd" => Ok(cwd.map_or_else(|| json!({}), |pwd| json!({ "pwd": pwd }))),
        "title" => {
            let title = status.and_then(|status| status.title.clone());
            Ok(json!({ "title": title.unwrap_or_default() }))
        }
        "size" => size(line, key).await,
        "list_dir" => dirs::list_dir(cwd.as_deref(), &args),
        "program_status" => Ok(json!({ "records": [] })),
        _ => Err(ApiError::unsupported(&format!("{PREFIX}{method}"))),
    }
}

impl Line {
    /// A terminal of the session that was read last, and what it says of
    /// itself.
    fn terminal(&self, key: BlockKey) -> Result<(&Block, &Live), ApiError> {
        let view = self.whole()?.view;
        let gone = || ApiError::not_found("the block has just gone");
        let block = view.block(key).ok_or_else(gone)?;
        if !is_terminal(block) {
            let kind = &block.made_by.creator;
            let what = format!("a terminal's method on a block of {kind}");
            return Err(ApiError::unsupported(&what));
        }
        Ok((block, view.live_of(key).ok_or_else(gone)?))
    }

    /// Types `text`, escape sequences included, with nothing of anyone else in
    /// between.
    pub(super) async fn type_text(
        &mut self,
        to: wire::BlockRef,
        text: &str,
    ) -> Result<(), ApiError> {
        let operation = phux_client::org::mint_operation();
        let sending = Sending {
            operation: wire::OperationId::from_bytes(*operation.as_bytes()),
            block: to,
            act: Act::Program,
            input: wire::Opaque::new(EVENTS, events_bytes(&events_of(text))),
            quiet_ms: None,
            for_reader: None,
        };
        let sent = self.link().await?.send_input(&sending).await;
        self.settle(sent)
    }

    /// What runs in front. The mirror does not keep what only a terminal says.
    async fn foreground(&mut self, key: BlockKey) -> Result<Option<Foreground>, ApiError> {
        let session = self.whole()?.view.session().key;
        let session = wire::SessionKey::from_bytes(*session.as_bytes());
        let blocks = self.link().await?.blocks_of(session).await;
        let blocks = self.settle(blocks)?;
        let of = blocks
            .iter()
            .find(|of| of.block.key.as_bytes() == key.as_bytes());
        let detail = of.and_then(|of| of.status.as_ref()?.detail.clone());
        let detail = detail.and_then(|detail| serde_json::from_value::<Detail>(detail).ok());
        let occupant = detail.and_then(|detail| detail.occupant);
        Ok(occupant.map(|occupant| Foreground {
            name: occupant.foreground,
            is_pane_shell: occupant.is_pane_shell,
        }))
    }
}

/// The screen and all that it showed before.
async fn format(line: &mut Line, key: BlockKey, args: &Args) -> Result<Value, ApiError> {
    let reading = Reading::of(args)?;
    let ask = ScreenAsked {
        scrollback: Some(ROW_WINDOW_ALL),
        cells: false,
        format: reading.wire(),
    };
    let screen = screen(line, key, &ask).await?;
    reading.answer(screen)
}

/// The size its program was told, whether or not anyone shows it.
async fn size(line: &mut Line, key: BlockKey) -> Result<Value, ApiError> {
    let ask = ScreenAsked {
        scrollback: None,
        cells: false,
        format: Reading::of(&Args::new())?.wire(),
    };
    let screen = screen(line, key, &ask).await?;
    Ok(json!({ "columns": screen.cols, "rows": screen.rows }))
}

async fn screen(
    line: &mut Line,
    key: BlockKey,
    ask: &ScreenAsked,
) -> Result<ScreenState, ApiError> {
    let nonsense = |why: serde_json::Error| internal(why.to_string());
    let ask = serde_json::to_vec(ask).map_err(nonsense)?;
    let ask = wire::Opaque::new(SCREEN_JSON, ask);
    let of = line.reference(key)?;
    let answer = line.link().await?.read_block(of, GET_SCREEN, ask).await;
    let answer = line.settle(answer)?;
    serde_json::from_slice(&answer.bytes).map_err(nonsense)
}

/// What it exited with; -1 when that is not known, nothing while it runs.
fn exit_code(block: &Block) -> Option<i32> {
    let outcome = block.run.as_ref()?.outcome.as_ref()?;
    Some(match outcome {
        Open::Known(Outcome::Exited { code }) => *code,
        _ => -1,
    })
}
