//! Rex's session edits: labels, closing, and rearranging blocks.

use phux_client::kill::KillOutcome;
use phux_client::layout::{ArrangementDoc, LayoutMutation, SplitDir};
use phux_client::pane_move::PaneMoveError;
use phux_protocol::ids::{ResourceId, SessionId};
use phux_protocol::wire::info::SessionInfo;
use serde_json::{Value, json};

use crate::host::{ApiError, Args};
use crate::rex::args;

use super::conn::{Ctx, Found, find_block};
use super::{errors, ids, layout, view};

/// `{revision}` after an edit of `session`.
async fn revised(ctx: &mut Ctx, session: SessionId) -> Result<Value, ApiError> {
    Ok(json!({ "revision": ctx.revision(session).await? }))
}

/// `session.set_label`.
pub(super) async fn set_label(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let label = args::required(args, "label")?;
    let mut notices = Vec::new();
    let conn = ctx.conn().await?;
    let result =
        phux_client::session::rename_checked(conn, &found.session.name, label, &mut notices).await;
    result.map_err(|error| rename_error(ctx, &error))?;
    revised(ctx, found.session.id).await
}

fn rename_error(ctx: &mut Ctx, error: &phux_client::session::RenameError) -> ApiError {
    use phux_client::session::RenameError as E;
    match error {
        E::Attach(attach) => {
            ctx.forget_if_broken(Some(attach));
            errors::attach(attach)
        }
        E::Org(org) => {
            ctx.forget_if_broken(errors::org_attach(org));
            errors::org(org)
        }
        E::NoSuchSession(_) | E::SessionGone => {
            ApiError::new("session_not_found", error.to_string())
        }
        E::AlreadyExists { .. } => ApiError::new("conflict", error.to_string()),
        E::Refused(refusal) => errors::refusal_error(refusal, error.to_string()),
        _ => ApiError::bad_request(error.to_string()),
    }
}

/// `session.set_block_label`: an empty label clears it.
pub(super) async fn set_block_label(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let block = find_block(&found.snapshot, args::required(args, "block_id")?)?
        .id
        .clone();
    let label = args::text(args, "label")?.filter(|label| !label.is_empty());
    let inventory = phux_client::org::fetch(
        ctx.conn().await?,
        phux_protocol::wire::frame::OrgFilter::All,
        1,
    )
    .await;
    let inventory = ctx.settle_org(inventory)?;
    let key = inventory
        .resource_by_live(&block)
        .ok_or_else(|| ApiError::not_found(format!("no record for {}", ids::block_id(&block))))?
        .key;
    let renamed = phux_client::org::rename_resource(ctx.conn().await?, key, label).await;
    ctx.settle_org(renamed)?;
    revised(ctx, found.session.id).await
}

/// The group `window_id` names in `doc`, as an index.
fn window_index(
    doc: &ArrangementDoc,
    session: &SessionInfo,
    window: &str,
) -> Result<usize, ApiError> {
    let missing = || ApiError::not_found(format!("no window {window}"));
    let (token, group) = ids::parse_window(window).ok_or_else(missing)?;
    if token != ids::session_token(session) {
        return Err(missing());
    }
    doc.groups
        .iter()
        .position(|candidate| candidate.id == group)
        .ok_or_else(missing)
}

/// `session.set_window_label`.
pub(super) async fn set_window_label(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let window = args::required(args, "window_id")?;
    let label = args::text(args, "label")?.unwrap_or_default().to_owned();
    let read = ctx.arranged(found.session.id).await?.doc;
    let mut doc = read.clone();
    let index = window_index(&doc, &found.session, window)?;
    doc.groups[index].rename(label);
    save(ctx, found.session.id, &read, &doc).await
}

/// Saves what `doc` changes in `read`, the arrangement it was made from;
/// `{revision}`.
async fn save(
    ctx: &mut Ctx,
    session: SessionId,
    read: &ArrangementDoc,
    doc: &ArrangementDoc,
) -> Result<Value, ApiError> {
    let result = ctx.layout_ops(session).await?.save(read, doc).await;
    ctx.settle_layout(result)?;
    revised(ctx, session).await
}

/// `session.destroy`.
pub(super) async fn destroy(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let key = found
        .session
        .key
        .ok_or_else(|| ApiError::unsupported("destroying a session on this server"))?;
    let result = phux_client::kill::kill_session(ctx.conn().await?, key, &found.session.name).await;
    result.map_err(|error| ApiError::new("internal", error.to_string()))?;
    Ok(json!({}))
}

/// `block.close`: the named block, else the focused block of the window
/// or the active window.
pub(super) async fn close_block(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let arranged = ctx.arranged(found.session.id).await?;
    let block = match args::optional(args, "block_id")? {
        Some(id) => find_block(&found.snapshot, id)?.id.clone(),
        None => focused(
            &arranged.doc,
            &found.session,
            args::optional(args, "window_id")?,
        )?,
    };
    kill(ctx, &block).await?;
    let revision = ctx.revision(found.session.id).await?;
    Ok(json!({ "block_id": ids::block_id(&block), "revision": revision }))
}

/// The stored focus of `window`, or of the active window.
pub(super) fn focused(
    doc: &ArrangementDoc,
    session: &SessionInfo,
    window: Option<&str>,
) -> Result<ResourceId, ApiError> {
    let index = match window {
        Some(window) => window_index(doc, session, window)?,
        None => doc.active,
    };
    let group = doc
        .groups
        .get(index)
        .ok_or_else(|| ApiError::not_found("the session has no windows"))?;
    let leaves = group
        .state
        .tree
        .as_ref()
        .map_or_default(|tree| tree.leaves());
    group
        .state
        .focus
        .as_ref()
        .filter(|focus| leaves.contains(focus))
        .or_else(|| leaves.first().copied())
        .cloned()
        .ok_or_else(|| ApiError::not_found("the window has no blocks"))
}

/// Closes one Terminal. Never a batch: `KILL_RESOURCES` naming every
/// Terminal of a persistent session deletes the session too.
async fn kill(ctx: &mut Ctx, block: &ResourceId) -> Result<(), ApiError> {
    let result = phux_client::kill::kill_resource(ctx.conn().await?, 1, block.clone()).await;
    match ctx.settle(result)?.0 {
        KillOutcome::Killed => Ok(()),
        KillOutcome::Refused(message) => Err(ApiError::bad_request(message)),
        other => Err(errors::internal(format!(
            "closing {}: {other:?}",
            ids::block_id(block)
        ))),
    }
}

/// `session.close_window`: closes every block in the window, those stacked
/// behind another included.
pub(super) async fn close_window(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let doc = ctx.arranged(found.session.id).await?.doc;
    let index = match args::optional(args, "window_id")? {
        Some(window) => window_index(&doc, &found.session, window)?,
        None => doc.active,
    };
    let blocks = doc.panes_in(index);
    if blocks.is_empty() {
        return Err(ApiError::not_found("the session has no such window"));
    }
    // Closing them one by one would end all but the last before the server
    // refuses.
    if doc.groups[index].locked {
        return Err(ApiError::bad_request(
            "the window is locked; unlock it first",
        ));
    }
    for block in &blocks {
        kill(ctx, block).await?;
    }
    revised(ctx, found.session.id).await
}

/// `session.swap_blocks`.
pub(super) async fn swap(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let first = find_block(&found.snapshot, args::required(args, "block_id")?)?
        .id
        .clone();
    let second = find_block(&found.snapshot, args::required(args, "other_block_id")?)?
        .id
        .clone();
    mutate(
        ctx,
        found.session.id,
        LayoutMutation::Swap { first, second },
    )
    .await?;
    revised(ctx, found.session.id).await
}

/// One arrangement edit.
pub(super) async fn mutate(
    ctx: &mut Ctx,
    session: SessionId,
    mutation: LayoutMutation,
) -> Result<ArrangementDoc, ApiError> {
    let result = ctx.layout_ops(session).await?.mutate(mutation).await;
    ctx.settle_layout(result)
}

/// Where `session.move_block` and `session.new_split` put new space.
#[derive(Debug, Clone, Copy)]
pub(super) struct Side {
    /// Horizontal is side by side.
    pub(super) dir: SplitDir,
    /// The share of the before side.
    pub(super) ratio: f32,
    /// Whether the new part goes before the anchor.
    pub(super) before: bool,
}

impl Side {
    /// `direction`, `side`, and `ratio` from a call.
    pub(super) fn parse(args: &Args) -> Result<Self, ApiError> {
        let before = match args::optional(args, "side")? {
            None | Some("after") => false,
            Some("before") => true,
            Some(other) => {
                return Err(ApiError::bad_request(format!(
                    "side must be before or after, not {other:?}"
                )));
            }
        };
        Ok(Self {
            dir: layout::parse_direction(args.get("direction"))?.unwrap_or(SplitDir::Horizontal),
            ratio: layout::parse_ratio(args.get("ratio"))?,
            before,
        })
    }
}

/// `session.move_block`: a placed block moves beside the anchor; a
/// detached one is placed there.
pub(super) async fn move_block(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let source = find_block(&found.snapshot, args::required(args, "block_id")?)?
        .id
        .clone();
    let anchor = find_block(&found.snapshot, args::required(args, "anchor_block_id")?)?
        .id
        .clone();
    let side = Side::parse(args)?;
    let doc = ctx.arranged(found.session.id).await?.doc;
    if doc.group_of(&source).is_some() {
        move_placed(ctx, &source, &anchor, side).await?;
    } else {
        let split = LayoutMutation::Split {
            target: anchor.clone(),
            new_pane: source.clone(),
            dir: side.dir,
            ratio: side.ratio,
        };
        mutate(ctx, found.session.id, split).await?;
    }
    if side.before {
        let swap = LayoutMutation::Swap {
            first: source.clone(),
            second: anchor.clone(),
        };
        mutate(ctx, found.session.id, swap).await?;
    }
    let arranged = ctx.arranged(found.session.id).await?;
    let token = ids::session_token(&found.session);
    let created = split_between(&arranged.doc, &token, &source, &anchor);
    Ok(json!({ "created_split_id": created, "revision": arranged.revision }))
}

/// The id of the innermost split between blocks `a` and `b`, or `null`.
pub(super) fn split_between(
    doc: &ArrangementDoc,
    token: &str,
    a: &ResourceId,
    b: &ResourceId,
) -> Value {
    view::group_of(doc, a)
        .and_then(|group| {
            let path = layout::common_split(group.state.tree.as_ref()?, a, b)?;
            Some(ids::split_id(token, &group.id, &path))
        })
        .map_or(Value::Null, Value::from)
}

async fn move_placed(
    ctx: &mut Ctx,
    source: &ResourceId,
    anchor: &ResourceId,
    side: Side,
) -> Result<(), ApiError> {
    let conn = ctx.conn().await?;
    let result = phux_client::pane_move::move_pane(
        conn,
        source.clone(),
        anchor.clone(),
        side.dir,
        side.ratio,
    )
    .await;
    result.map(drop).map_err(|error| move_error(ctx, &error))
}

fn move_error(ctx: &mut Ctx, error: &PaneMoveError) -> ApiError {
    match error {
        PaneMoveError::Transport(attach) => {
            ctx.forget_if_broken(Some(attach));
            errors::attach(attach)
        }
        PaneMoveError::Org(org) => errors::org(org),
        PaneMoveError::Layout(layout) => errors::layout(layout),
        PaneMoveError::UnknownPane { .. } => ApiError::not_found(error.to_string()),
        PaneMoveError::SamePane | PaneMoveError::SatellitePane => {
            ApiError::bad_request(error.to_string())
        }
        _ => ApiError::new("conflict", error.to_string()),
    }
}

/// `session.resize_pane`: moves the border between two blocks.
pub(super) async fn resize_pane(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let Found { snapshot, session } = ctx.session(args).await?;
    let before = find_block(&snapshot, args::required(args, "before_block_id")?)?
        .id
        .clone();
    let after = find_block(&snapshot, args::required(args, "after_block_id")?)?
        .id
        .clone();
    let dir = layout::parse_direction(args.get("direction"))?
        .ok_or_else(|| ApiError::bad_request("direction is required"))?;
    let ratio = layout::parse_ratio(args.get("ratio"))?;
    let read = ctx.arranged(session.id).await?.doc;
    let mut doc = read.clone();
    let edited = doc.groups.iter_mut().find_map(|group| {
        let tree = group.state.tree.as_ref()?;
        let resized = layout::set_border(tree, dir, (&before, &after), ratio)?;
        group.state.tree = Some(resized);
        Some(())
    });
    edited.ok_or_else(|| {
        ApiError::not_found(format!(
            "no {} border between {} and {}",
            view::direction_word(dir),
            ids::block_id(&before),
            ids::block_id(&after)
        ))
    })?;
    save(ctx, session.id, &read, &doc).await
}
