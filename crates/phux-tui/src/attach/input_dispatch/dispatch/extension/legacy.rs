//! Captured legacy handles belong to this attach, never process-wide Jobs.
use super::*;
use crate::attach::plugin_session::legacy::LegacyInvocation;
use tokio::sync::oneshot::error::TryRecvError;

impl<W: crate::attach::RenderSink> EventEnv<'_, '_, W> {
    pub(super) async fn start_captured_action(
        &mut self,
        sessions: &mut plugin_session::Sessions,
        launch: plugin_session::Launch,
    ) -> bool {
        let mut changed = false;
        let legacy = self
            .ctx
            .plugin_catalog
            .action(&launch.request.plugin_id, &launch.request.action_id)
            .is_some_and(|(_, action)| {
                action.protocol == phux_config::plugin::ActionProtocol::Legacy
            });
        if legacy {
            let Some(server) = self.conn.server_id().map(<[u8]>::to_vec) else {
                self.extension_notice(
                    "Plugin action refused",
                    "no negotiated connection incarnation",
                );
                return true;
            };
            match LegacyInvocation::start(launch, self.ctx.plugin_catalog, server) {
                Ok(invocation) => sessions.legacy.push(invocation),
                Err(reason) => {
                    self.extension_notice("Plugin action refused", &reason);
                    changed = true;
                }
            }
        } else {
            if let Some(mut invocation) = sessions.active.take() {
                changed |= self.remove_owned_views(&mut invocation);
                invocation.shutdown().await;
            }
            match self.start_extension(launch).await {
                Ok(invocation) => sessions.active = Some(invocation),
                Err(reason) => {
                    self.extension_notice("Plugin action refused", &reason);
                    changed = true;
                }
            }
        }
        changed
    }

    pub(super) async fn poll_legacy_action(
        &mut self,
        sessions: &mut plugin_session::Sessions,
    ) -> bool {
        let mut changed = false;
        let mut pending = std::mem::take(&mut sessions.legacy);
        // Revoke every stale owner before waiting on any slow sibling cleanup.
        for invocation in &mut pending {
            if !self.legacy_context_current(invocation) {
                invocation.cancel();
            }
        }
        for mut invocation in pending {
            let (keep, updated) = self.poll_one_legacy(&mut invocation).await;
            changed |= updated;
            if keep {
                sessions.legacy.push(invocation);
            }
        }
        changed
    }

    async fn poll_one_legacy(&mut self, invocation: &mut LegacyInvocation) -> (bool, bool) {
        if !self.legacy_context_current(invocation) {
            tracing::debug!(
                scope_retired = invocation.scope_retired,
                generation = invocation.launch.generation == self.ctx.plugin_catalog.generation,
                server = self.conn.server_id() == Some(invocation.server.as_slice()),
                caller = self.legacy_caller_current(invocation),
                target = self.legacy_target_current(invocation),
                "legacy caller lifetime retired"
            );
            invocation.shutdown().await;
            return (false, false);
        }
        let result = match invocation.action.try_finish() {
            Ok(result) => result.map_err(|error| error.to_string()),
            Err(TryRecvError::Empty) => return (true, false),
            Err(TryRecvError::Closed) => Err("legacy worker completion channel closed".into()),
        };
        invocation.completion_seen = true;
        let request = &invocation.launch.request;
        if let Some(toast) = crate::attach::plugin_actions::completion_toast(
            request.plugin_id.clone(),
            request.action_id.clone(),
            result,
        ) {
            let lines = toast
                .lines
                .iter()
                .map(|line| plugin_session::dialog::display_text(line, 4096))
                .collect();
            self.ctx
                .overlays
                .push(Box::new(crate::render::overlay::ToastOverlay::passthrough(
                    &toast.title,
                    lines,
                    self.ctx.theme,
                )));
            return (false, true);
        }
        (false, false)
    }

    fn legacy_context_current(&self, invocation: &LegacyInvocation) -> bool {
        if invocation.scope_retired
            || *self.ctx.detach_pending
            || self.ctx.switch_request.is_some()
            || self.ctx.host_switch_request.is_some()
        {
            return false;
        }
        invocation.launch.generation == self.ctx.plugin_catalog.generation
            && self.conn.server_id() == Some(invocation.server.as_slice())
            && self.legacy_caller_current(invocation)
            && self.legacy_target_current(invocation)
    }

    fn legacy_caller_current(&self, invocation: &LegacyInvocation) -> bool {
        let before = &invocation.launch.request.context;
        let current = crate::attach::plugin_actions::capture_context(
            self.ctx,
            invocation.launch.anchor.as_ref(),
        );
        before.client == current.client
            && before.target.session == current.target.session
            && before.target.session_handle == current.target.session_handle
            && before.target.route == current.target.route
            && before.target.transport == current.target.transport
    }

    fn legacy_target_current(&self, invocation: &LegacyInvocation) -> bool {
        let target = &invocation.launch.request.context.target;
        if target.arrangement.is_some()
            && !self
                .ctx
                .plugin_action_placement
                .is_some_and(|placement| placement.matches_arrangement(target))
        {
            return false;
        }
        if invocation.launch.replica.is_some()
            && invocation
                .launch
                .anchor
                .as_ref()
                .is_none_or(|anchor| self.ctx.engine_kernel.published(anchor).is_none())
        {
            return false;
        }
        invocation.presentation_exists(self.ctx.workspace, self.panes)
    }
}
