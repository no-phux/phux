//! Lua operations that address panes and floating layers by identity.

use std::collections::HashMap;

use crate::attach::pane_state::PaneSlot;
use crate::layout::{self, LayoutMutation, apply_mutation};

use super::*;

const FLOAT_LAYER_PREFIX: &str = "layer:float/";

pub(super) fn parse_layer(id: &str) -> Result<ResourceId, ApiError> {
    let block = id.strip_prefix(FLOAT_LAYER_PREFIX).ok_or_else(|| {
        if id.starts_with("layer:") {
            return ApiError::bad_request("only floating layers can be closed");
        }
        ApiError::not_found(format!("no floating layer {id}"))
    })?;
    phux_lua::parse_block(block)
}

type Reply = Sender<Result<Value, ApiError>>;

pub(super) fn can_open(ctx: &super::super::DispatchCtx<'_>) -> Result<(), ApiError> {
    if !ctx.pending_floating.is_empty() {
        return Err(ApiError::new("busy", "a popup is already opening"));
    }
    Ok(())
}

pub(super) async fn close_layer(
    id: ResourceId,
    reply: Reply,
    ctx: &mut super::super::DispatchCtx<'_>,
    conn: &mut Connection,
    panes: &HashMap<ResourceId, PaneSlot>,
    pending: &mut Option<PendingFloat>,
) -> Result<(), AttachError> {
    if crate::attach::floating::floating_pane(panes) != Some(&id) {
        let _ = reply.send(Err(ApiError::not_found(
            "the floating layer is no longer open",
        )));
        return Ok(());
    }
    let request = ctx.take_request_id();
    ctx.expected_closes.insert(id.clone());
    conn.send(&FrameKind::Command {
        request_id: request,
        command: Command::KillResource {
            terminal_id: id,
            operation_id: None,
        },
    })
    .await?;
    *pending = Some(PendingFloat {
        request,
        reply,
        operation: FloatOperation::Close,
    });
    Ok(())
}

pub(super) fn answer_actions(
    ran: &Result<bool, AttachError>,
    opening: bool,
    reply: Reply,
    ctx: &super::super::DispatchCtx<'_>,
    pending: &mut Option<PendingFloat>,
) {
    let result = match ran {
        Ok(_) if opening => {
            if let Some(&request) = ctx.pending_floating.keys().next() {
                *pending = Some(PendingFloat {
                    request,
                    reply,
                    operation: FloatOperation::Open,
                });
                return;
            }
            Err(ApiError::new("failed", "popup did not start"))
        }
        Ok(_) => Ok(Value::Null),
        Err(error) => Err(ApiError::new("failed", error.to_string())),
    };
    let _ = reply.send(result);
}

pub(super) fn move_pane(
    scope: &phux_lua::Scope,
    focus: Option<&ResourceId>,
    direction: Direction,
    ctx: &mut super::super::DispatchCtx<'_>,
) -> Result<bool, ApiError> {
    if !ctx.layout_read_complete {
        return Err(ApiError::new("busy", "the arrangement is still loading"));
    }
    let pane = match &scope.block_id {
        Some(block) => phux_lua::parse_block(block)?,
        None => focus
            .cloned()
            .ok_or_else(|| ApiError::not_found("no focused pane"))?,
    };
    let index = ctx
        .workspace
        .group_of(&pane)
        .ok_or_else(|| ApiError::not_found("the pane is not in a tab"))?;
    let Some(tree) = ctx.workspace.groups[index].state.tree.as_ref() else {
        return Ok(false);
    };
    let direction = match direction {
        Direction::Left => layout::Direction::Left,
        Direction::Right => layout::Direction::Right,
        Direction::Up => layout::Direction::Up,
        Direction::Down => layout::Direction::Down,
    };
    let Some(neighbor) = layout::focus_direction(
        tree,
        ctx.workspace
            .slot_of(&pane)
            .map_or(&pane, layout::Slot::showing),
        direction,
    ) else {
        return Ok(false);
    };
    apply_mutation(
        ctx.workspace,
        &LayoutMutation::Swap {
            first: pane,
            second: neighbor,
        },
    )
    .map_err(|error| ApiError::bad_request(error.to_string()))?;
    ctx.geometry.reconcile(ctx.workspace);
    crate::attach::input_dispatch::DragGrab::retire_divider(ctx.drag);
    *ctx.arrangement_write_owed = true;
    Ok(true)
}

impl LuaState {
    /// Resolve a popup request once the native frame handler has applied
    /// the corresponding spawn or close.
    pub(in crate::attach::driver::loop_state) fn float_result(
        &mut self,
        frame: &FrameKind,
    ) -> Option<impl FnOnce(&HashMap<ResourceId, PaneSlot>) + use<>> {
        let pending = self.float.as_ref()?;
        let result = match (frame, pending.operation) {
            (FrameKind::ResourceSpawned { request_id, result }, FloatOperation::Open)
                if *request_id == pending.request =>
            {
                result.spawned_id().cloned().map(Some).ok_or_else(|| {
                    ApiError::new(
                        "failed",
                        format!("could not open floating layer: {result:?}"),
                    )
                })
            }
            (FrameKind::CommandResult { request_id, result }, FloatOperation::Close)
                if *request_id == pending.request =>
            {
                match result {
                    CommandResult::Ok => Ok(None),
                    CommandResult::Error { message, .. } => {
                        Err(ApiError::new("failed", message.clone()))
                    }
                    _ => Err(ApiError::new(
                        "failed",
                        "the server did not confirm the popup closed",
                    )),
                }
            }
            (
                FrameKind::Error {
                    request_id: Some(request_id),
                    message,
                    ..
                },
                _,
            ) if *request_id == pending.request => Err(ApiError::new("failed", message.clone())),
            _ => return None,
        };
        let pending = self.float.take()?;
        Some(move |panes: &HashMap<ResourceId, PaneSlot>| {
            let _ = pending
                .reply
                .send(result.and_then(|pane| opened_layer(panes, pane)));
        })
    }
}

fn opened_layer(
    panes: &HashMap<ResourceId, PaneSlot>,
    pane: Option<ResourceId>,
) -> Result<Value, ApiError> {
    let Some(pane) = pane else {
        return Ok(Value::Null);
    };
    if crate::attach::floating::floating_pane(panes) != Some(&pane) {
        return Err(ApiError::new("failed", "the popup could not be shown"));
    }
    let block_id = phux_lua::block_id(&pane);
    Ok(json!({
        "layer_id": format!("{FLOAT_LAYER_PREFIX}{block_id}"),
        "block_ids": [block_id],
    }))
}
