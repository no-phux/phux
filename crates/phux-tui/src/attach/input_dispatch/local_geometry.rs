//! Native resize calculations over a projection; only ratio deltas are retained.

use phux_protocol::ResourceId;

use super::DispatchCtx;
use super::ctx::DividerGrab;
use crate::attach::actions;
use crate::layout::Direction;

/// Keyboard and captured effects share the native cell floors and ratio owner.
/// The stable group and anchor are explicit: never substitute the active group.
pub(super) fn resize(
    ctx: &mut DispatchCtx<'_>,
    group: [u8; 16],
    anchor: &ResourceId,
    direction: Direction,
    amount: i16,
) -> Result<bool, String> {
    let candidate = {
        let projected = ctx.geometry.project(ctx.workspace);
        let mut state = projected
            .groups
            .iter()
            .find(|window| window.id == group)
            .ok_or_else(|| "the original presentation retired".to_owned())?
            .state
            .clone();
        state.focus = Some(anchor.clone());
        actions::apply_resize(&state, direction, amount, ctx.viewport, ctx.sidebar)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "native cell floor reached".to_owned())?
    };
    let tree = candidate
        .tree
        .as_ref()
        .ok_or_else(|| "the original presentation is empty".to_owned())?;
    ctx.geometry
        .record(ctx.workspace, group, tree)
        .map_err(|error| error.to_string())
}

/// Divider motion uses the same projection and ratio store, including 0/1 banks.
pub(super) fn drag(ctx: &mut DispatchCtx<'_>, grab: &DividerGrab, x: u16, y: u16) -> bool {
    if grab.retired {
        return false;
    }
    if ctx
        .workspace
        .groups
        .get(ctx.workspace.active)
        .map(|group| group.id)
        != Some(grab.group)
    {
        return false;
    }
    let candidate = {
        let projected = ctx.geometry.project(ctx.workspace);
        let Some(window) = projected
            .groups
            .iter()
            .find(|window| window.id == grab.group)
        else {
            return false;
        };
        actions::apply_divider_resize(
            &window.state,
            &grab.node_path,
            grab.axis,
            (x, y),
            ctx.viewport,
            ctx.bar,
            ctx.sidebar,
        )
        .ok()
        .flatten()
    };
    let Some(tree) = candidate.as_ref().and_then(|state| state.tree.as_ref()) else {
        return false;
    };
    ctx.geometry
        .record(ctx.workspace, grab.group, tree)
        .unwrap_or(false)
}
