//! What only reads a session.

use serde_json::{Value, json};

use super::line::{Line, Which, sessions};
use super::server;
use crate::host::{ApiError, Args};
use crate::rex::args;

pub(super) async fn list(line: &mut Line) -> Result<Value, ApiError> {
    let host = line.host().await?;
    let all: Vec<_> = sessions(&host)
        .map(|one| json!({ "session_id": format!("session:{}", one.key), "label": one.name }))
        .collect();
    Ok(json!({ "sessions": all }))
}

pub(super) async fn view(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    line.watch(Which::of(args)?).await?;
    Ok(line.whole()?.json())
}

/// A session is streamed to a client that shows it. A script has nothing to
/// show, so it gets the view.
pub(super) async fn attach(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    let view = view(line, args).await?;
    let client = server::client_id(line.link().await?.client());
    Ok(json!({ "client_id": client, "view": view }))
}

/// Nothing was attached.
pub(super) async fn detach(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    line.watch(Which::of(args)?).await?;
    Ok(json!({}))
}

pub(super) async fn list_blocks(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    line.watch(Which::of(args)?).await?;
    Ok(line.whole()?.blocks())
}

pub(super) async fn describe_block(line: &mut Line, args: &Args) -> Result<Value, ApiError> {
    line.watch(Which::of(args)?).await?;
    let block = line.block(args::required(args, "block_id")?)?;
    let whole = line.whole()?;
    let block = whole.view.block(block).map(|block| whole.listed(block));
    Ok(json!({ "block": block }))
}
