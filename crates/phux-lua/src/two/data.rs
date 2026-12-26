//! Values that the server keeps for scripts and plugins, on the host or on a
//! session, a window or a block, and lets go with it.

use phux_client::blocks::DataRow;
use phux_protocol::v2::{self as wire, DataAt};
use serde_json::{Value, json};

use super::change::written;
use super::ids;
use super::line::{Line, Which, find};
use crate::host::{ApiError, Args};
use crate::rex::args;

/// Before every one of its methods.
pub(super) const PREFIX: &str = "phux.data.";

pub(super) async fn call(line: &mut Line, method: &str, args: &Args) -> Result<Value, ApiError> {
    match method {
        "get" => get(line, args).await,
        "list" => list(line, args).await,
        "set" => set(line, args).await,
        _ => Err(ApiError::unsupported(&format!("{PREFIX}{method}"))),
    }
}

/// A key that is not there has revision 0, which `set` takes as "still not
/// there".
async fn get(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let key = args::required(args, "key")?;
    let rows = read(line, args, key, false).await?;
    let row = rows.into_iter().next().map(said).transpose()?;
    Ok(row.unwrap_or_else(|| json!({ "key": key, "revision": 0 })))
}

async fn list(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let prefix = args::text(args, "prefix")?.unwrap_or_default();
    let rows = read(line, args, prefix, true).await?;
    let values = rows.into_iter().map(said).collect::<Result<Vec<_>, _>>()?;
    Ok(json!({ "values": values }))
}

/// Without a `value` the key goes. With the `revision` that a script read, it
/// is refused when someone else was there first.
async fn set(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let key = args::required(args, "key")?;
    let value = args.get("value").filter(|value| !value.is_null());
    let value = value.map(|value| written(Some(value)));
    let expected = args::integer(args, "revision")?.map(u64::try_from);
    let expected = expected.transpose();
    let expected = expected.map_err(|_| ApiError::bad_request("revision must not be negative"))?;
    let at = place(line, args).await?;
    let server = line.link().await?;
    let done = server.data_write(at, key, value.as_deref(), expected);
    let done = done.await;
    line.settle(done)?;
    Ok(json!({}))
}

async fn read(
    line: &mut Line,
    args: &Args,
    key: &str,
    is_prefix: bool,
) -> Result<Vec<DataRow>, ApiError> {
    let at = place(line, args).await?;
    let rows = line.link().await?.data_read(at, key, is_prefix).await;
    line.settle(rows)
}

/// What the values belong to: the one thing that is named, else the host.
async fn place(line: &mut Line, args: &Args) -> Result<DataAt, ApiError> {
    if let Some(id) = args::optional(args, "block_id")? {
        line.watch(Which::Holding(id)).await?;
        let block = line.block(id)?;
        return Ok(DataAt::Block(wire::BlockKey::from_bytes(*block.as_bytes())));
    }
    if let Some(id) = args::optional(args, "window_id")? {
        let missing = || ApiError::not_found(format!("no window {id}"));
        let (_, tab) = ids::parse_window(id).ok_or_else(missing)?;
        return Ok(DataAt::Tab(wire::TabKey::from_bytes(*tab.as_bytes())));
    }
    if let Some(query) = args::optional(args, "session_id")? {
        let host = line.host().await?;
        return Ok(DataAt::Session(find(&host, query)?.key));
    }
    Ok(DataAt::Host)
}

fn said(row: DataRow) -> Result<Value, ApiError> {
    let value = String::from_utf8(row.value.unwrap_or_default());
    let value = value
        .map_err(|_| ApiError::bad_request(format!("the value of {:?} is no text", row.key)))?;
    Ok(json!({ "key": row.key, "value": value, "revision": row.revision.unwrap_or(0) }))
}
