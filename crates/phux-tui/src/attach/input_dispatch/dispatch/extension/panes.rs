//! Local arrangement effects and exact-activation disposable pane ownership.
use super::facts::Facts;
use super::{Effect, EffectResult, EffectValue, EventEnv, Invocation, refused, success};
use crate::attach::plugin_session::{OwnedPane, Pending};
use phux_config::plugin::PluginPanePlacement;
use phux_protocol::ResourceId;
use phux_protocol::wire::frame::{Command, Committed, FrameKind, LaunchSpec};

impl<W: crate::attach::RenderSink> EventEnv<'_, '_, W> {
    pub(super) async fn extension_pane_effect(
        &mut self,
        invocation: &mut Invocation,
        effect: &Effect,
        facts: &Facts,
    ) -> EffectResult {
        match effect {
            Effect::FocusPane { pane } => self.extension_focus(pane, facts),
            Effect::ResizePane { direction, amount } => {
                self.extension_resize(invocation, *direction, *amount)
            }
            Effect::ClosePane { handle } => self.extension_close(invocation, handle).await,
            _ => refused("effect is not a pane operation"),
        }
    }

    fn extension_focus(&mut self, pane: &str, facts: &Facts) -> EffectResult {
        let Some(target) = facts
            .page
            .resources
            .iter()
            .filter_map(|record| record.live.as_ref())
            .find(|id| id.to_string() == pane)
        else {
            return refused("pane is outside the captured session");
        };
        if let Some(floating) = crate::attach::floating::floating_pane(self.panes) {
            return if floating == target {
                success(EffectValue::Focused)
            } else {
                refused("close the floating presentation before focusing another pane")
            };
        }
        let Some(window) = window_for(self.ctx.workspace, target) else {
            return refused("pane is not visible in this client's arrangement");
        };
        super::super::super::args::focus_terminal(self.ctx.workspace, window, target.clone());
        *self.ctx.zoomed = None;
        self.ctx
            .focus_history
            .transition(self.focused_resource, Some(target.clone()));
        crate::attach::pane_state::reanchor_predict_to_pane(self.predict, self.panes, target);
        success(EffectValue::Focused)
    }

    fn extension_resize(
        &mut self,
        invocation: &Invocation,
        direction: phux_plugin::wire::ResizeDirection,
        amount: u16,
    ) -> EffectResult {
        use crate::layout::Direction as D;
        use phux_plugin::wire::ResizeDirection as R;
        if !self.ctx.layout_read_complete {
            return refused("arrangement read is incomplete");
        }
        let Some(anchor) = invocation.anchor.as_ref() else {
            return refused("no captured pane");
        };
        let Some(window) = self.extension_anchor_window(invocation) else {
            return refused("captured pane is no longer visible");
        };
        let direction = match direction {
            R::Left => D::Left,
            R::Right => D::Right,
            R::Up => D::Up,
            R::Down => D::Down,
        };
        let group = self.ctx.workspace.groups[window].id;
        match crate::attach::input_dispatch::local_geometry::resize(
            self.ctx,
            group,
            anchor,
            direction,
            i16::try_from(amount).unwrap_or(100),
        ) {
            Ok(true) => success(EffectValue::Resized),
            Ok(false) => refused("no resizable boundary in that direction"),
            Err(error) => refused(&error),
        }
    }

    pub(super) async fn extension_open(
        &self,
        invocation: &mut Invocation,
        id: u64,
        pane: &str,
        placement: PluginPanePlacement,
        facts: &Facts,
    ) -> Result<(), EffectResult> {
        let (entry, anchor, _) = self.admit_extension_open(invocation, pane, placement)?;
        let state_path = phux_plugin::paths::default_plugin_state_dir(&entry.plugin_id);
        phux_plugin::paths::create_state_dir(&state_path)
            .map_err(|error| refused(error.to_string()))?;
        let courier = invocation
            .session
            .invocation_path()
            .ok_or_else(|| refused("invocation endpoint already moved into teardown"))?;
        let mut env = entry.spawn_env();
        env.push((
            "PHUX_PLUGIN_INVOCATION".into(),
            courier.display().to_string(),
        ));
        let launch = LaunchSpec::new(entry.command.clone())
            .with_cwd(Some(entry.plugin_root.display().to_string()))
            .with_env(env);
        self.begin_extension_resource(invocation, facts, launch)
            .await?;
        invocation.pending = Some(Pending::Create {
            id,
            anchor,
            title: entry.title,
            placement,
        });
        Ok(())
    }

    pub(super) async fn finish_extension_open(
        &mut self,
        invocation: &mut Invocation,
        receipt: Committed,
        witness_error: Option<String>,
        anchor: ResourceId,
        title: &str,
        placement: PluginPanePlacement,
    ) -> EffectResult {
        let Some(target) = receipt.target else {
            return EffectResult::UnknownDelivery { reason: "creation lacks an exact execution receipt; original operation retained, do not retry Open".into() };
        };
        let handle = format!("pane-{}", invocation.next_handle);
        invocation.next_handle += 1;
        // Data is owned before any fallible local admission/presentation.
        let owned = OwnedPane {
            target: target.clone(),
            resource: receipt.resource,
            group: None,
        };
        invocation.owned.insert(handle.clone(), owned.clone());
        if receipt.resource.is_none() {
            return EffectResult::UnknownDelivery {
                reason: "creation lacks a durable resource identity; original operation and execution retained".into(),
            };
        }
        if let Some(reason) = witness_error {
            return EffectResult::UnknownDelivery {
                reason: format!(
                    "native pane created; durable witness update unconfirmed: {reason}"
                ),
            };
        }
        let window = match self.admit_created_open(invocation, &owned, placement).await {
            Ok(window) => window,
            Err(result) => {
                return self
                    .abandon_extension_open(invocation, &handle, result)
                    .await;
            }
        };
        if let Err(reason) =
            self.place_extension_pane(&anchor, window, &target.resource, title, placement)
        {
            return self
                .abandon_extension_open(invocation, &handle, refused(reason))
                .await;
        }
        if let Some(owned) = invocation.owned.get_mut(&handle) {
            owned.group = self
                .ctx
                .workspace
                .groups
                .get(self.ctx.workspace.active)
                .map(|group| group.id);
        }
        let request_id = self.ctx.take_request_id();
        invocation
            .pending_binds
            .insert(request_id, target.resource.clone());
        let command = Command::attach_terminal(
            target.resource,
            crate::attach::attach_role::pane_attach_role(),
        );
        if let Err(error) = self
            .conn
            .send(&FrameKind::Command {
                request_id,
                command,
            })
            .await
        {
            return EffectResult::UnknownDelivery {
                reason: error.to_string(),
            };
        }
        success(EffectValue::Opened { handle })
    }
    async fn abandon_extension_open(
        &mut self,
        invocation: &mut Invocation,
        handle: &str,
        rejected: EffectResult,
    ) -> EffectResult {
        let cleanup = self.extension_close(invocation, handle).await;
        if matches!(cleanup, EffectResult::Success { .. }) {
            return rejected;
        }
        EffectResult::UnknownDelivery {
            reason: format!(
                "original presentation rejected; exact created execution cleanup unconfirmed: {cleanup:?}"
            ),
        }
    }

    fn admit_extension_open(
        &self,
        invocation: &Invocation,
        pane: &str,
        placement: PluginPanePlacement,
    ) -> Result<
        (
            crate::attach::plugin_panes::PluginPaneEntry,
            ResourceId,
            usize,
        ),
        EffectResult,
    > {
        self.admit_extension_placement(invocation, placement)?;
        let entry = self
            .ctx
            .plugin_panes
            .iter()
            .find(|entry| {
                entry.plugin_id == invocation.contribution.plugin && entry.pane_id == pane
            })
            .cloned()
            .ok_or_else(|| refused("pane is not declared by the invoking plugin"))?;
        let anchor = invocation
            .anchor
            .clone()
            .ok_or_else(|| refused("no captured pane anchor"))?;
        let window = self
            .extension_anchor_window(invocation)
            .ok_or_else(|| refused("captured anchor group is no longer visible"))?;
        Ok((entry, anchor, window))
    }

    fn admit_extension_placement(
        &self,
        invocation: &Invocation,
        placement: PluginPanePlacement,
    ) -> Result<(), EffectResult> {
        if !matches!(self.ctx.control_dial, Some(crate::attach::Dial::Uds(_)))
            || invocation.context.target.satellite.is_some()
        {
            return Err(EffectResult::Unsupported {
                reason: "the captured host has no executable mapping for this local plugin package"
                    .into(),
            });
        }
        if !self.ctx.layout_read_complete {
            return Err(refused("arrangement read is incomplete"));
        }
        if invocation.unknown_creation {
            return Err(refused(
                "an earlier native creation is unresolved; creation is not replayable",
            ));
        }
        if invocation.owned.len() >= 16 {
            return Err(refused("invocation pane limit reached"));
        }
        if placement == PluginPanePlacement::Overlay
            && crate::attach::floating::floating_pane(self.panes).is_some()
        {
            return Err(refused("another floating pane is already open"));
        }
        Ok(())
    }

    fn place_extension_pane(
        &mut self,
        anchor: &ResourceId,
        window: usize,
        id: &ResourceId,
        title: &str,
        placement: PluginPanePlacement,
    ) -> Result<(), String> {
        use crate::layout::{LayoutState, SplitDir};
        match placement {
            PluginPanePlacement::Split | PluginPanePlacement::Zoomed => {
                let current = &self.ctx.workspace.groups[window].state;
                let anchored = LayoutState {
                    tree: current.tree.clone(),
                    focus: Some(anchor.clone()),
                };
                let state = crate::attach::actions::apply_split(
                    &anchored,
                    id.clone(),
                    SplitDir::Horizontal,
                )
                .map_err(|e| e.to_string())?;
                self.ctx.workspace.groups[window].state = state;
                self.ctx.workspace.select(window);
                if placement == PluginPanePlacement::Zoomed {
                    *self.ctx.zoomed = Some(id.clone());
                }
            }
            PluginPanePlacement::Tab => {
                self.ctx.workspace.add_group(title.to_owned(), id.clone());
            }
            PluginPanePlacement::Overlay => {
                let mut slot =
                    crate::attach::pane_state::PaneSlot::new().map_err(|e| e.to_string())?;
                slot.floating = Some(title.to_owned());
                self.panes.insert(id.clone(), slot);
                return Ok(());
            }
        }
        self.ctx.geometry.reconcile(self.ctx.workspace);
        crate::attach::input_dispatch::DragGrab::retire_divider(self.ctx.drag);
        self.ctx
            .focus_history
            .transition(self.focused_resource, Some(id.clone()));
        self.predict.clear();
        *self.ctx.arrangement_write_owed = true;
        Ok(())
    }

    pub(in crate::attach::input_dispatch::dispatch) async fn extension_close(
        &mut self,
        invocation: &mut Invocation,
        handle: &str,
    ) -> EffectResult {
        let Some(owned) = invocation.owned.get(handle) else {
            return refused("handle is not owned by this invocation");
        };
        let Some(conn) = invocation.control.as_mut() else {
            return refused("control connection unavailable");
        };
        if let Err(result) = crate::attach::plugin_session::retirement::close(conn, owned).await {
            return result;
        }
        let Some(owned) = invocation.owned.remove(handle) else {
            return refused("handle already closed");
        };
        self.remove_owned_view(&owned);
        if let Some(courier) = &invocation.courier
            && let Err(reason) = courier.confirmed(&[owned]).await
        {
            return EffectResult::UnknownDelivery { reason };
        }
        success(EffectValue::Closed)
    }

    pub(super) fn remove_owned_views(&mut self, invocation: &mut Invocation) -> bool {
        invocation.retire_dialog();
        for owned in invocation.owned.values() {
            self.remove_owned_view(owned);
        }
        !invocation.owned.is_empty()
    }

    fn remove_owned_arrangement(&mut self, owned: &OwnedPane) -> bool {
        let Some(group) = self
            .ctx
            .workspace
            .groups
            .iter_mut()
            .find(|group| Some(group.id) == owned.group)
        else {
            return false;
        };
        let previous_focus = group.state.focus.clone();
        let Ok(mut state) =
            crate::attach::actions::apply_terminal_closed(&group.state, &owned.target.resource)
        else {
            return false;
        };
        if previous_focus.as_ref() != Some(&owned.target.resource) {
            state.focus = previous_focus;
        }
        group.state = state;
        self.ctx.geometry.reconcile(self.ctx.workspace);
        self.ctx.workspace.prune_empty_groups();
        self.ctx.geometry.reconcile(self.ctx.workspace);
        crate::attach::input_dispatch::DragGrab::retire_divider(self.ctx.drag);
        true
    }

    fn remove_owned_view(&mut self, owned: &OwnedPane) {
        let id = &owned.target.resource;
        if self
            .panes
            .get(id)
            .is_some_and(|slot| slot.floating.is_some())
        {
            self.panes.remove(id);
        } else if self.remove_owned_arrangement(owned) {
            *self.ctx.arrangement_write_owed = true;
        }
        if self.ctx.zoomed.as_ref() == Some(id) {
            *self.ctx.zoomed = None;
        }
        if self.focused_resource.as_ref() == Some(id) {
            *self.focused_resource = self
                .ctx
                .workspace
                .active_group()
                .and_then(|state| state.focus.clone());
            self.predict.clear();
        }
    }
}

fn window_for(workspace: &crate::layout::ArrangementDoc, pane: &ResourceId) -> Option<usize> {
    let mut matches = workspace
        .groups
        .iter()
        .enumerate()
        .filter(|(_, group)| {
            group
                .state
                .tree
                .as_ref()
                .is_some_and(|tree| crate::layout::leaves(tree).contains(pane))
        })
        .map(|(index, _)| index);
    let index = matches.next()?;
    matches.next().is_none().then_some(index)
}
