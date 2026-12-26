//! Rex's session reads.

use serde_json::{Value, json};

use crate::host::{ApiError, Args};
use crate::rex::args;

use super::conn::{Ctx, find_block};
use super::{server, view};

/// `session.list`.
pub(super) async fn list(ctx: &mut Ctx) -> Result<Value, ApiError> {
    Ok(view::session_list(&ctx.snapshot().await?))
}

/// `session.view`.
pub(super) async fn view(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let arranged = ctx.arranged(found.session.id).await?;
    Ok(view::session_view(
        &found.snapshot,
        &found.session,
        &arranged,
    ))
}

/// `session.attach`: phux streams a session to a client that attaches to
/// it; a script has nothing to attach, so it gets the view.
pub(super) async fn attach(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let view = view(ctx, args).await?;
    Ok(json!({ "client_id": server::client_id(), "view": view }))
}

/// `session.detach`: nothing was attached.
pub(super) async fn detach(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    ctx.session(args).await?;
    Ok(json!({}))
}

/// `session.list_blocks`.
pub(super) async fn list_blocks(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let arranged = ctx.arranged(found.session.id).await?;
    Ok(view::list_blocks(
        &found.snapshot,
        &found.session,
        &arranged.doc,
    ))
}

/// `session.describe_block`: the block's listing. phux has no per-block
/// API catalogue to add.
pub(super) async fn describe_block(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let info = find_block(&found.snapshot, args::required(args, "block_id")?)?;
    let arranged = ctx.read_arrangement(found.session.id).await?;
    let doc = arranged.as_ref().map(|read| &read.document);
    let empty = phux_client::layout::ArrangementDoc::default();
    let token = super::ids::session_token(&found.session);
    let mut block = view::listed_block(info, &token, doc.unwrap_or(&empty));
    if let Some(name) = arranged.as_ref().and_then(|read| {
        read.members
            .iter()
            .find(|record| record.live.as_ref() == Some(&info.id))?
            .name
            .as_deref()
    }) {
        block["label"] = name.into();
    }
    Ok(json!({ "block": block }))
}
