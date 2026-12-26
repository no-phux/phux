//! Rex's methods that create blocks: `session.create`, `session.new_window`,
//! `session.new_split`, and `session.new_block`.
//!
//! A layout is created leaf by leaf. Its first block takes the whole new
//! space; each split then starts its `after` side's first block beside the
//! first block of its `before` side, and both sides are filled in the same
//! way inside their own space.

use std::collections::BTreeMap;

use phux_client::layout::{LayoutMutation, SplitDir};
use phux_client::selector::Selector;
use phux_client::session::{CreateEmptyOutcome, CreateOutcome, CreateSessionRequest};
use phux_client::spawn::{PlacedSpawn, PlacedSpawnError};
use phux_protocol::ids::{GroupId, ResourceId, ResourceKind, SessionKey};
use phux_protocol::wire::frame::{
    Command, CreatePlacement, ExitPolicy, FrameKind, LaunchMode, LaunchSpec, SessionLifetime,
    SpawnResult,
};
use phux_protocol::wire::info::SessionInfo;
use serde_json::{Value, json};

use crate::host::{ApiError, Args};
use crate::rex::args;
use crate::rex::launch::{self, Launch};

use super::conn::{Ctx, find_block, find_session};
use super::edits::{self, Side, split_between};
use super::layout::{self, Spec};
use super::{errors, ids, terminal, view};

/// What a created layout left behind.
#[derive(Debug, Default)]
struct Realized {
    /// The blocks, in layout order.
    blocks: Vec<ResourceId>,
    /// For each split, in layout order, a block on each side.
    splits: Vec<(ResourceId, ResourceId)>,
}

/// A session's durable key, which creating in it needs.
fn key(session: &SessionInfo) -> Result<SessionKey, ApiError> {
    session
        .key
        .ok_or_else(|| ApiError::unsupported("creating blocks on this server"))
}

/// `layout`, or a single shell when it is absent.
fn spec(args: &Args) -> Result<Spec, ApiError> {
    match args.get("layout") {
        None | Some(Value::Null) => Ok(layout::shell()),
        Some(value) => layout::parse(value),
    }
}

/// Starts one Terminal in `session`: in a new group, or unplaced.
async fn create(
    ctx: &mut Ctx,
    session: SessionKey,
    launch: &Launch,
    placement: Option<CreatePlacement>,
) -> Result<ResourceId, ApiError> {
    let command = Command::ResourceCreate {
        operation: phux_client::org::mint_operation(),
        session,
        kind: ResourceKind::Terminal,
        launch: Some(Box::new(
            LaunchSpec::new(launch.argv.clone()).with_cwd(launch.cwd.clone()),
        )),
        name: launch.label.clone(),
        on_exit: ExitPolicy::Remove,
        launch_mode: LaunchMode::Immediate,
        placement: placement.map(Box::new),
        retain_secs: None,
    };
    let result = phux_client::org::commit(ctx.conn().await?, 1, command).await;
    let receipt = ctx.settle_org(result)?;
    let id = receipt
        .target
        .map(|target| target.resource)
        .ok_or_else(|| errors::internal("the server created the block but named no terminal"))?;
    started(ctx, &id, launch).await?;
    Ok(id)
}

/// Types a new block's `initial_input`.
async fn started(ctx: &mut Ctx, id: &ResourceId, launch: &Launch) -> Result<(), ApiError> {
    match &launch.initial_input {
        Some(text) => terminal::type_text(ctx, id, text).await,
        None => Ok(()),
    }
}

/// Starts one Terminal in a new split beside `anchor`, which keeps `ratio`.
async fn beside(
    ctx: &mut Ctx,
    anchor: &ResourceId,
    launch: &Launch,
    (dir, ratio): (SplitDir, f32),
) -> Result<ResourceId, ApiError> {
    let local = anchor
        .local_id()
        .ok_or_else(|| ApiError::unsupported("splitting a satellite's block"))?;
    let frame = FrameKind::SpawnResource {
        request_id: 1,
        group: GroupId::new(1),
        command: (!launch.argv.is_empty()).then(|| launch.argv.clone()),
        cwd: launch.cwd.clone(),
        env: None,
        term: None,
        satellite: None,
        owner_terminal: None,
        agent_session: None,
        initial_size: None,
        resource: None,
    };
    let placed =
        PlacedSpawn::from_spawn_frame(frame, dir, ratio, None).map_err(|e| placed_error(&e))?;
    let result = placed
        .run(ctx.socket(), &Selector::ResourceId(local), 1)
        .await;
    let id = match result.map_err(|e| placed_error(&e))?.0 {
        SpawnResult::Ok(id) | SpawnResult::Replayed { id, .. } => id,
        other => return Err(errors::internal(format!("split failed: {other:?}"))),
    };
    if let Some(label) = &launch.label {
        label_block(ctx, &id, label).await?;
    }
    started(ctx, &id, launch).await?;
    Ok(id)
}

fn placed_error(error: &PlacedSpawnError) -> ApiError {
    match error {
        PlacedSpawnError::Attach(attach) => errors::attach(attach),
        PlacedSpawnError::Organization(org) => errors::org(org),
        PlacedSpawnError::Invalid(_) | PlacedSpawnError::Ambiguous(_) => {
            ApiError::bad_request(error.to_string())
        }
        PlacedSpawnError::Miss(_) | PlacedSpawnError::NotPlaced => {
            ApiError::not_found(error.to_string())
        }
        _ => errors::internal(error.to_string()),
    }
}

/// Labels a block that was started without one.
async fn label_block(ctx: &mut Ctx, id: &ResourceId, label: &str) -> Result<(), ApiError> {
    let inventory = phux_client::org::fetch(
        ctx.conn().await?,
        phux_protocol::wire::frame::OrgFilter::All,
        1,
    )
    .await;
    let inventory = ctx.settle_org(inventory)?;
    let Some(record) = inventory.resource_by_live(id) else {
        return Err(ApiError::not_found(format!(
            "no record for {}",
            ids::block_id(id)
        )));
    };
    let renamed =
        phux_client::org::rename_resource(ctx.conn().await?, record.key, Some(label)).await;
    ctx.settle_org(renamed).map(drop)
}

/// Fills `existing`'s space with `spec`, whose first block `existing` is.
async fn realize(ctx: &mut Ctx, spec: &Spec, existing: &ResourceId) -> Result<Realized, ApiError> {
    let mut out = Realized::default();
    let mut work = vec![(spec, existing.clone())];
    // Depth first, before sides ahead of after sides: layout order.
    while let Some((spec, leaf)) = work.pop() {
        match spec {
            Spec::Block(_) => out.blocks.push(leaf),
            Spec::Split {
                dir,
                ratio,
                before,
                after,
            } => {
                let new = beside(ctx, &leaf, after.first(), (*dir, *ratio)).await?;
                out.splits.push((leaf.clone(), new.clone()));
                work.push((after, new));
                work.push((before, leaf));
            }
        }
    }
    Ok(out)
}

/// The window `block` sits in.
async fn window_of(
    ctx: &mut Ctx,
    session: &SessionInfo,
    block: &ResourceId,
) -> Result<(Value, u64), ApiError> {
    let arranged = ctx.arranged(session.id).await?;
    let window = view::group_of(&arranged.doc, block)
        .map(|group| ids::window_id(&ids::session_token(session), &group.id))
        .ok_or_else(|| errors::internal("the new block is in no window"))?;
    Ok((window.into(), arranged.revision))
}

/// Names the window `block` sits in.
async fn label_window(
    ctx: &mut Ctx,
    session: &SessionInfo,
    block: &ResourceId,
    label: Option<&str>,
) -> Result<(), ApiError> {
    let Some(label) = label else {
        return Ok(());
    };
    let (window, _) = window_of(ctx, session, block).await?;
    let mut args = Args::new();
    args.insert("session_id".into(), ids::session_id(session).into());
    args.insert("window_id".into(), window);
    args.insert("label".into(), label.into());
    edits::set_window_label(ctx, &args).await.map(drop)
}

/// A window from `spec` whose first block is `first`; Rex's created-window
/// document.
async fn fill_window(
    ctx: &mut Ctx,
    session: &SessionInfo,
    (spec, first): (&Spec, &ResourceId),
    label: Option<&str>,
) -> Result<Value, ApiError> {
    let realized = realize(ctx, spec, first).await?;
    label_window(ctx, session, first, label).await?;
    let (window, revision) = window_of(ctx, session, first).await?;
    Ok(json!({
        "window_id": window,
        "block_ids": block_ids(&realized.blocks),
        "revision": revision,
    }))
}

fn block_ids(blocks: &[ResourceId]) -> Vec<String> {
    blocks.iter().map(ids::block_id).collect()
}

/// `session.new_window`: create the tab before the calling client activates it.
pub(super) async fn new_window(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let spec = spec(args)?;
    let label = args::optional(args, "window_label")?;
    window(ctx, &found.session, &spec, label).await
}

async fn window(
    ctx: &mut Ctx,
    session: &SessionInfo,
    spec: &Spec,
    label: Option<&str>,
) -> Result<Value, ApiError> {
    let key = key(session)?;
    let first = create(ctx, key, spec.first(), Some(CreatePlacement::NewGroup)).await?;
    fill_window(ctx, session, (spec, &first), label).await
}

/// `session.new_block`: a Terminal in the session but in no window.
pub(super) async fn new_block(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    launch::check_flavor(args.get("flavor"))?;
    let mut launch = launch::parse_options(args.get("options"))?;
    launch.label = args::optional(args, "label")?.map(str::to_owned);
    let id = create(ctx, key(&found.session)?, &launch, None).await?;
    let revision = ctx.revision(found.session.id).await?;
    Ok(json!({ "block_id": ids::block_id(&id), "revision": revision }))
}

/// `session.new_split`: a layout beside a block. Anchoring on a split is
/// not supported: phux creates a block only beside another block.
pub(super) async fn new_split(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let found = ctx.session(args).await?;
    let spec = spec(args)?;
    let side = Side::parse(args)?;
    let anchor = match args::optional(args, "anchor_id")? {
        Some(id) if id.starts_with("split:") => {
            return Err(ApiError::unsupported("anchoring a new split on a split"));
        }
        Some(id) => find_block(&found.snapshot, id)?.id.clone(),
        None => {
            let doc = ctx.arranged(found.session.id).await?.doc;
            edits::focused(&doc, &found.session, args::optional(args, "window_id")?)?
        }
    };
    let first = beside(ctx, &anchor, spec.first(), (side.dir, side.ratio)).await?;
    if side.before {
        let swap = LayoutMutation::Swap {
            first: anchor.clone(),
            second: first.clone(),
        };
        edits::mutate(ctx, found.session.id, swap).await?;
    }
    let realized = realize(ctx, &spec, &first).await?;
    let arranged = ctx.arranged(found.session.id).await?;
    let token = ids::session_token(&found.session);
    let split_ids: Vec<Value> = std::iter::once((anchor.clone(), first))
        .chain(realized.splits)
        .map(|(a, b)| split_between(&arranged.doc, &token, &a, &b))
        .collect();
    Ok(json!({
        "anchor_id": ids::block_id(&anchor),
        "block_ids": block_ids(&realized.blocks),
        "split_ids": split_ids,
        "revision": arranged.revision,
    }))
}

/// `session.create`: a persistent session, with its first windows.
pub(super) async fn create_session(ctx: &mut Ctx, args: &Args) -> Result<Value, ApiError> {
    let windows = initial_windows(args)?;
    let name = match args::optional(args, "label")? {
        Some(label) => label.to_owned(),
        None => free_name(&ctx.snapshot().await?),
    };
    let Some(((first_spec, first_label), rest)) = windows.split_first() else {
        create_empty(ctx, &name).await?;
        let session = named(ctx, &name).await?;
        return Ok(json!({ "session_id": ids::session_id(&session) }));
    };
    let seed = seed(ctx, &name, first_spec.first()).await?;
    let session = named(ctx, &name).await?;
    started(ctx, &seed, first_spec.first()).await?;
    let mut created =
        vec![fill_window(ctx, &session, (first_spec, &seed), first_label.as_deref()).await?];
    for (spec, label) in rest {
        created.push(window(ctx, &session, spec, label.as_deref()).await?);
    }
    Ok(json!({ "session_id": ids::session_id(&session), "initial_windows": created }))
}

/// `initial_windows` as layouts and labels.
fn initial_windows(args: &Args) -> Result<Vec<(Spec, Option<String>)>, ApiError> {
    let windows = match args.get("initial_windows") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(windows)) => windows,
        Some(_) => return Err(ApiError::bad_request("initial_windows must be a list")),
    };
    windows
        .iter()
        .map(|window| {
            let window = window
                .as_object()
                .ok_or_else(|| ApiError::bad_request("each initial window must be a table"))?;
            let label = args::optional(window, "window_label")?.map(str::to_owned);
            Ok((spec(window)?, label))
        })
        .collect()
}

/// The first `lua-N` no session is named.
fn free_name(snapshot: &phux_protocol::wire::info::SessionSnapshot) -> String {
    (1..=snapshot.sessions.len() + 1)
        .map(|n| format!("lua-{n}"))
        .find(|name| {
            snapshot
                .sessions
                .iter()
                .all(|session| session.name != *name)
        })
        .unwrap_or_default()
}

/// The session named `name`, freshly read.
async fn named(ctx: &mut Ctx, name: &str) -> Result<SessionInfo, ApiError> {
    let snapshot = ctx.snapshot().await?;
    find_session(&snapshot, name).cloned()
}

async fn create_empty(ctx: &mut Ctx, name: &str) -> Result<(), ApiError> {
    let mut notices = Vec::new();
    let conn = ctx.conn().await?;
    let result = phux_client::session::create_empty_session(conn, name, &mut notices).await;
    match result.map_err(|error| create_error(ctx, error))? {
        CreateEmptyOutcome::Created => Ok(()),
        CreateEmptyOutcome::Refused(refusal) => Err(errors::refusal_error(
            &refusal,
            phux_client::org::refusal_sentence(&refusal),
        )),
        other => Err(errors::internal(format!(
            "creating session {name:?}: {other:?}"
        ))),
    }
}

/// Creates session `name` with `launch` as its seed; the seed's id.
async fn seed(ctx: &mut Ctx, name: &str, launch: &Launch) -> Result<ResourceId, ApiError> {
    let env = BTreeMap::new();
    let request = CreateSessionRequest {
        name,
        command: (!launch.argv.is_empty()).then_some(launch.argv.as_slice()),
        cwd: launch.cwd.as_deref(),
        env: &env,
        agent_session: None,
        idempotency_key: None,
        lifetime: SessionLifetime::Persistent,
        attrs: &[],
    };
    let mut notices = Vec::new();
    let conn = ctx.conn().await?;
    let result = phux_client::session::create_session(conn, &request, &mut notices).await;
    let terminal = match result.map_err(|error| create_error(ctx, error))? {
        CreateOutcome::Created(terminal) => terminal,
        CreateOutcome::Refused(refusal) => {
            return Err(errors::refusal_error(
                &refusal,
                phux_client::org::refusal_sentence(&refusal),
            ));
        }
        other => {
            return Err(errors::internal(format!(
                "creating session {name:?}: {other:?}"
            )));
        }
    };
    let id = u32::try_from(terminal).map_err(|_| errors::internal("terminal id out of range"))?;
    let id = ResourceId::local(id);
    if let Some(label) = &launch.label {
        label_block(ctx, &id, label).await?;
    }
    Ok(id)
}

fn create_error(ctx: &mut Ctx, error: phux_client::session::CreateSessionError) -> ApiError {
    use phux_client::session::CreateSessionError as E;
    match error {
        E::Attach(attach) => {
            ctx.forget_if_broken(Some(&attach));
            errors::attach(&attach)
        }
        E::Org(org) => {
            ctx.forget_if_broken(errors::org_attach(&org));
            errors::org(&org)
        }
    }
}
