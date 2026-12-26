//! What changes or closes something. Each is one small request that names only
//! what it changes.

use phux_client::blocks::LinkError;
use phux_client_core::blocks::Request;
use phux_core::SessionKey;
use phux_core::block::{self as core, Axis, BlockKey, CloseTarget, PlaceAt, Share};
use phux_protocol::v2 as wire;
use serde_json::{Value, json};

use super::line::{Line, Which, reason};
use super::open::{axis, share};
use crate::host::{ApiError, Args};
use crate::rex::args;

/// Where something goes beside a block.
#[derive(Debug, Clone, Copy)]
pub(super) struct Side {
    side: core::Side,
    /// The part of the left or upper side.
    share: Share,
}

impl Side {
    /// `direction`, `side` and `ratio` of a call.
    pub(super) fn parse(args: &Args) -> Result<Self, ApiError> {
        let axis = axis(args)?.unwrap_or(Axis::Row);
        let after = Self::after(axis, share(args)?);
        match args::optional(args, "side")? {
            None | Some("after") => Ok(after),
            Some("before") => Ok(Self {
                side: after.side.opposite(),
                ..after
            }),
            Some(other) => Err(ApiError::bad_request(format!(
                "side must be before or after, not {other:?}"
            ))),
        }
    }

    pub(super) const fn after(axis: Axis, share: Share) -> Self {
        let side = match axis {
            Axis::Row => core::Side::Right,
            Axis::Column => core::Side::Below,
        };
        Self { side, share }
    }

    pub(super) const fn of(self, block: BlockKey) -> PlaceAt {
        PlaceAt::Beside {
            block,
            side: self.side,
            share: Some(self.share),
        }
    }
}

pub(super) const fn key_of(made: &wire::Made) -> BlockKey {
    BlockKey::from_bytes(*made.block.block.as_bytes())
}

/// How a session counts after a request.
pub(super) fn revision(applied: &wire::Applied, of: SessionKey) -> Option<u64> {
    let mut views = applied.views.iter();
    let view = views.find(|view| view.session.as_bytes() == of.as_bytes())?;
    Some(view.view)
}

impl Line {
    /// Have it done in a session; `{revision}`.
    async fn revised(&mut self, of: SessionKey, request: &Request) -> Result<Value, ApiError> {
        let applied = self.apply(request).await?;
        Ok(json!({ "revision": revision(&applied, of) }))
    }
}

pub(super) async fn set_label(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let label = args::required(args, "label")?.to_owned();
    let rename = Request::rename_session(session, label);
    line.revised(session, &rename).await
}

/// `label`; an empty one clears the name.
fn new_name(args: &Args) -> Result<Option<String>, ApiError> {
    Ok(args::optional(args, "label")?.map(str::to_owned))
}

pub(super) async fn set_block_label(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let block = line.block(args::required(args, "block_id")?)?;
    let rename = Request::rename_block(block, new_name(args)?);
    line.revised(session, &rename).await
}

pub(super) async fn set_window_label(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let tab = line.tab(args::required(args, "window_id")?)?;
    let rename = Request::rename_tab(tab, new_name(args)?);
    line.revised(session, &rename).await
}

pub(super) async fn swap(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let first = line.block(args::required(args, "block_id")?)?;
    let second = line.block(args::required(args, "other_block_id")?)?;
    line.revised(session, &Request::swap(first, second)).await
}

pub(super) async fn move_block(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let block = line.block(args::required(args, "block_id")?)?;
    let anchor = line.block(args::required(args, "anchor_block_id")?)?;
    let place = Request::place(block, Side::parse(args)?.of(anchor));
    let applied = line.apply(&place).await?;
    line.watch_key(session).await?;
    let border = line.whole()?.between(block, anchor);
    Ok(json!({
        "created_split_id": border.map(|(id, _)| id),
        "revision": revision(&applied, session),
    }))
}

/// Moves the border between two blocks.
pub(super) async fn resize_pane(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let before = args::required(args, "before_block_id")?;
    let after = args::required(args, "after_block_id")?;
    let (first, second) = (line.block(before)?, line.block(after)?);
    let axis = axis(args)?.ok_or_else(|| ApiError::bad_request("direction is required"))?;
    let share = share(args)?;
    let border = line.whole()?.between(first, second);
    if !border.is_some_and(|(_, border)| border.axis == axis && border.in_order) {
        let why = format!("no such border between {before} and {after}");
        return Err(ApiError::not_found(why));
    }
    let divider = Request::divider(first, second, share);
    line.revised(session, &divider).await
}

pub(super) async fn destroy(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let close = Request::close(CloseTarget::Session(session), 0);
    line.apply(&close).await?;
    Ok(json!({}))
}

/// Closes every block in the window, those stacked behind another included.
pub(super) async fn close_window(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let tab = match args::optional(args, "window_id")? {
        Some(id) => Some(line.tab(id)?),
        None => line.whole()?.shown_tab(),
    };
    let tab = tab.ok_or_else(|| ApiError::not_found("the session has no windows"))?;
    let close = Request::close(CloseTarget::Tab(tab), 0);
    line.revised(session, &close).await
}

/// The named block, else the one that has the keyboard.
pub(super) async fn close_block(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let session = line.watch(Which::of(args)?).await?;
    let block = match args::optional(args, "block_id")? {
        Some(id) => line.block(id)?,
        None => line.focused(args::optional(args, "window_id")?)?,
    };
    let id = line.whole()?.id(block);
    let close = Request::close(CloseTarget::Block(block), 0);
    let applied = line.apply(&close).await?;
    Ok(json!({ "block_id": id, "revision": revision(&applied, session) }))
}

/// Has a block do what its creator declares, whatever kind it is: `method`,
/// with `args` written as `format` says. What can't be undone is refused, since
/// a person has to say yes to that.
pub(super) async fn call_block(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let id = args::required(args, "block_id")?;
    let method = args::required(args, "method")?;
    let format = args::required(args, "format")?;
    let body = wire::Opaque::new(format, written(args.get("args")));
    line.watch(Which::Holding(id)).await?;
    let block = line.reference(line.block(id)?)?;
    let server = line.link().await?;
    let read = server.read_block(block, method, body.clone()).await;
    let answer = match read {
        Err(why) if does_more(&why) => server.call_block(block, method, body, false).await,
        answer => answer,
    };
    let answer = line.settle(answer)?;
    let text = || String::from_utf8_lossy(&answer.bytes).into_owned();
    let result: Value = serde_json::from_slice(&answer.bytes).unwrap_or_else(|_| text().into());
    Ok(json!({ "format": answer.format.as_str(), "result": result }))
}

/// Whether it was refused only for being asked as a read.
fn does_more(why: &LinkError) -> bool {
    reason(why) == Some("not_a_read")
}

/// What a script hands to a creator: a table as JSON, text as it is.
pub(super) fn written(value: Option<&Value>) -> Vec<u8> {
    match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(text)) => text.clone().into_bytes(),
        Some(table) => table.to_string().into_bytes(),
    }
}
