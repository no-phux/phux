//! Portable action polling on the real attach event path. Channels carry data;
//! this stack frame alone borrows the live client and validates admission.
use super::{AttachError, EventEnv};
use crate::attach::plugin_session::{self, Invocation, Pending, refused, success};
use phux_plugin::wire::{Effect, EffectResult, EffectValue};

mod creation;
mod facts;
mod legacy;
mod panes;
mod paste;
mod reads;

impl<W: crate::attach::RenderSink> EventEnv<'_, '_, W> {
    pub(super) async fn poll_extensions(&mut self) -> Result<bool, AttachError> {
        let mut sessions = std::mem::take(self.ctx.plugin_sessions);
        let mut changed = self.poll_profile(&mut sessions).await?;
        if let Some(launch) = sessions.queued.take() {
            changed |= self.start_captured_action(&mut sessions, launch).await;
        }
        changed |= self.poll_active_extension(&mut sessions).await?;
        changed |= self.poll_legacy_action(&mut sessions).await;
        *self.ctx.plugin_sessions = sessions;
        changed |= self.ctx.overlays.dismiss_expired();
        Ok(changed)
    }

    async fn poll_active_extension(
        &mut self,
        sessions: &mut plugin_session::Sessions,
    ) -> Result<bool, AttachError> {
        let Some(mut invocation) = sessions.active.take() else {
            return Ok(false);
        };
        let mut changed = false;
        if self.extension_context_current(&invocation) {
            let (keep, updated) = self.poll_invocation(&mut invocation).await?;
            changed |= updated;
            if keep {
                sessions.active = Some(invocation);
                return Ok(changed);
            }
        } else {
            tracing::info!(anchor = ?invocation.anchor, "portable invocation retired after attach/catalog/target replacement");
        }
        changed |= self.remove_owned_views(&mut invocation);
        invocation.shutdown().await;
        Ok(changed)
    }

    fn extension_current(&self, invocation: &Invocation) -> bool {
        !invocation.session.is_retired() && self.extension_context_current(invocation)
    }

    fn extension_context_current(&self, invocation: &Invocation) -> bool {
        if *self.ctx.detach_pending
            || self.ctx.switch_request.is_some()
            || self.ctx.host_switch_request.is_some()
        {
            return false;
        }
        if !self.extension_anchor_visible(invocation) {
            return false;
        }
        if invocation.context.target.arrangement.is_some()
            && !self
                .ctx
                .plugin_action_placement
                .is_some_and(|placement| placement.matches_arrangement(&invocation.context.target))
        {
            return false;
        }
        invocation.locally_current(
            self.ctx.plugin_catalog.generation,
            self.conn.server_id(),
            self.ctx.engine_kernel,
        )
    }

    async fn start_extension(&self, launch: plugin_session::Launch) -> Result<Invocation, String> {
        if launch.generation != self.ctx.plugin_catalog.generation {
            return Err("catalog generation replaced before launch".into());
        }
        let expected = phux_plugin::catalog::ContributionId::action(
            &launch.request.plugin_id,
            &launch.request.action_id,
        );
        if launch.contribution != expected {
            return Err("captured action contribution identity mismatch".into());
        }
        let server = self
            .conn
            .server_id()
            .ok_or("no negotiated connection incarnation")?
            .to_vec();
        let session = plugin_session::OwnedSession::start(
            self.ctx.plugin_catalog.clone(),
            launch.request.clone(),
        )
        .await?;
        Ok(Invocation {
            session,
            contribution: launch.contribution,
            completion_seen: false,
            pending_binds: std::collections::HashMap::new(),
            context: launch.request.context,
            generation: launch.generation,
            cwd: launch.cwd,
            server,
            anchor: launch.anchor,
            anchor_group: launch.anchor_group,
            replica: launch.replica,
            holder: launch.holder,
            pending: None,
            owned: std::collections::BTreeMap::new(),
            control: None,
            next_handle: 1,
            courier: None,
            pending_create: None,
            unknown_creation: false,
        })
    }

    async fn poll_invocation(
        &mut self,
        invocation: &mut Invocation,
    ) -> Result<(bool, bool), AttachError> {
        match invocation.session.try_finish() {
            Ok(output) => {
                invocation.completion_seen = true;
                if output.outcome != phux_plugin::session::SessionOutcome::Completed {
                    self.extension_notice("Plugin action ended", &output.diagnostics);
                }
                return Ok((false, true));
            }
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                self.extension_notice(
                    "Plugin action ended",
                    "action owner closed without a completion result",
                );
                invocation.completion_seen = true;
                return Ok((false, true));
            }
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
        }
        // Retirement fences effects immediately, but the same live caller
        // still drains/reaps and sees the eventual truthful failure result.
        if invocation.session.is_retired() {
            if let Some(courier) = &invocation.courier {
                courier.revoke();
            }
            let changed = invocation.pending.is_some();
            invocation.retire_dialog();
            invocation.pending_binds.clear();
            return Ok((true, changed));
        }
        if invocation.pending.is_some() {
            return self.poll_extension_answer(invocation).await;
        }
        let Ok(request) = invocation.session.try_next_request() else {
            return Ok((true, false));
        };
        let facts = match self.extension_facts(invocation).await {
            Ok(facts) => facts,
            Err(result) => {
                invocation.reply(request.id, result);
                return Ok((false, true));
            }
        };
        self.apply_extension_request(invocation, request, &facts)
            .await
    }

    async fn poll_extension_answer(
        &mut self,
        invocation: &mut Invocation,
    ) -> Result<(bool, bool), AttachError> {
        if matches!(invocation.pending, Some(Pending::Create { .. })) {
            return self.poll_extension_creation(invocation).await;
        }
        if matches!(invocation.pending, Some(Pending::Paste { .. })) {
            return self.poll_extension_paste_receipt(invocation).await;
        }
        if matches!(invocation.pending, Some(Pending::Paths(_))) {
            return self.poll_extension_paths(invocation).await;
        }
        let Some(Pending::Dialog { id, answer }) = invocation.pending.as_ref() else {
            return Ok((true, false));
        };
        let Some(result) = answer.take() else {
            return Ok((true, false));
        };
        let id = *id;
        let admission = self.extension_facts(invocation).await;
        invocation.retire_dialog();
        match admission {
            Ok(_) => {
                invocation.reply(id, result);
                Ok((true, true))
            }
            Err(result) => {
                invocation.reply(id, result);
                Ok((false, true))
            }
        }
    }

    async fn apply_extension_request(
        &mut self,
        invocation: &mut Invocation,
        request: phux_plugin::wire::EffectRequest,
        facts: &facts::Facts,
    ) -> Result<(bool, bool), AttachError> {
        let result = match &request.effect {
            Effect::Pick { .. } | Effect::Input { .. } => {
                if self.ctx.overlays.asking() {
                    refused("another question is already open")
                } else {
                    if let Some((overlay, answer)) =
                        plugin_session::dialog::overlay(&request.effect, self.ctx.theme)
                    {
                        self.ctx.overlays.push(overlay);
                        invocation.pending = Some(Pending::Dialog {
                            id: request.id,
                            answer,
                        });
                    }
                    return Ok((true, true));
                }
            }
            Effect::OpenPane { pane, placement } => {
                if let Err(result) = self
                    .extension_open(invocation, request.id, pane, *placement, facts)
                    .await
                {
                    invocation.reply(request.id, result);
                }
                return Ok((true, true));
            }
            Effect::ReadPanes => success(self.pane_facts(invocation, facts)),
            Effect::ReadScreen => self.extension_read_screen(invocation),
            Effect::ListPaths { query } => {
                return self
                    .extension_list_paths(invocation, request.id, query)
                    .await;
            }
            Effect::Notify { message, error } => {
                let title = if *error { "Plugin error" } else { "Plugin" };
                self.extension_notice(title, message);
                success(EffectValue::Notified)
            }
            Effect::Paste { text } => {
                return self.extension_paste(invocation, request.id, text).await;
            }
            _ => {
                self.extension_pane_effect(invocation, &request.effect, facts)
                    .await
            }
        };
        invocation.reply(request.id, result);
        Ok((true, true))
    }

    pub(super) async fn close_extension_float(
        &mut self,
        id: &phux_protocol::ResourceId,
    ) -> Option<bool> {
        let handle = self
            .ctx
            .plugin_sessions
            .active
            .as_ref()?
            .owned
            .iter()
            .find(|(_, pane)| &pane.target.resource == id)?
            .0
            .clone();
        let mut invocation = self.ctx.plugin_sessions.active.take()?;
        let result = self.extension_close(&mut invocation, &handle).await;
        let closed = matches!(result, EffectResult::Success { .. });
        if !closed {
            self.extension_notice("Plugin pane not closed", &format!("{result:?}"));
        }
        self.ctx.plugin_sessions.active = Some(invocation);
        Some(closed)
    }

    async fn poll_profile(
        &mut self,
        sessions: &mut plugin_session::Sessions,
    ) -> Result<bool, AttachError> {
        let Some(open) = sessions.profiles.pop_front() else {
            return Ok(false);
        };
        if open.generation != self.ctx.plugin_catalog.generation
            || !self.extension_visible(&open.anchor)
        {
            sessions.profiles.clear();
            return Ok(false);
        }
        let effects = super::run_action(&open.action, self.ctx, Some(&open.anchor), self.panes);
        super::apply_action_effects(
            effects,
            self.out,
            self.conn,
            self.ctx,
            self.focused_resource,
            self.predict,
            self.panes,
        )
        .await
    }

    fn extension_notice(&mut self, title: &str, message: &str) {
        self.ctx
            .overlays
            .push(Box::new(crate::render::overlay::ToastOverlay::passthrough(
                title,
                vec![plugin_session::dialog::display_text(message, 4096)],
                self.ctx.theme,
            )));
    }
}
