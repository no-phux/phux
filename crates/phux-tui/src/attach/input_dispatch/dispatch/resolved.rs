//! Resolved action execution, layout fences, and chord interception.

use super::{
    AttachError, ChordOutcome, DeferredArrangementEdit, EventEnv, InputEvent, ResourceId,
    StageOutcome, apply_action_effects, consume_chord, defers_for_layout_read, edits_workspace,
    run_action, scroll_focused_pane_viewport,
};
use crate::render::overlay::confirm::KILL_TARGETS_ARG;

impl<W: crate::attach::RenderSink> EventEnv<'_, '_, W> {
    /// Close the floating overlay, if one is open, by killing its
    /// Terminal. The slot goes at once so input and paint return to the
    /// layout without waiting for the close; `true` when one was open.
    pub(super) async fn dismiss_floating(&mut self) -> Result<bool, AttachError> {
        let Some(id) = crate::attach::floating::floating_pane(self.panes).cloned() else {
            return Ok(false);
        };
        if let Some(closed) = self.close_extension_float(&id).await {
            return Ok(closed);
        }
        self.panes.remove(&id);
        self.ctx.expected_closes.insert(id.clone());
        let request_id = self.ctx.take_request_id();
        self.conn
            .send(&super::super::args::kill_resource_frame(&id, request_id))
            .await?;
        Ok(true)
    }

    /// Close `pane` once its retained process exited, as a confirmed
    /// `kill-pane` (ADR-0124: Return or a click on it); false for a live one.
    pub(super) async fn close_exited(&mut self, pane: &ResourceId) -> Result<bool, AttachError> {
        if !crate::attach::pane_state::pane_exited(self.panes, pane) {
            return Ok(false);
        }
        let target = toml::Value::String(crate::render::overlay::confirm::selector(pane));
        let args = [(
            KILL_TARGETS_ARG.to_owned(),
            toml::Value::Array(vec![target]),
        )];
        let kill = crate::attach::resolved("kill-pane", args.into());
        self.run_resolved_from(&kill, phux_plugin::ActionSource::Tui)
            .await
    }

    /// Queue a hidden-view edit until the layout read completes. With no
    /// queue the keystroke is dropped: the fallback workspace is never edited.
    pub(super) fn defer_arrangement_edit(&mut self, action: &str) {
        let edit = match action {
            "close-view" => {
                let Some(target) = self.focused_resource.clone() else {
                    tracing::info!(
                        action = "close-view",
                        reason = "no focused view",
                        "arrangement save skipped"
                    );
                    return;
                };
                DeferredArrangementEdit::CloseView { target }
            }
            "reopen-views" => DeferredArrangementEdit::ReopenViews,
            _ => return,
        };
        if let Some(queue) = self.ctx.deferred_arrangement_edits.as_deref_mut() {
            tracing::info!(
                action,
                reason = "layout read fence",
                "arrangement save deferred"
            );
            queue.push(edit);
            if let Some(owed) = self.ctx.unloaded_arrangement_read.as_deref_mut() {
                *owed = true;
            }
        } else {
            tracing::info!(
                action,
                reason = "layout read fence",
                "arrangement save skipped"
            );
        }
    }

    /// Run an action through the path every trigger shares; true iff the
    /// action or floating overlay dismissal needs a full repaint.
    pub(super) async fn run_resolved(
        &mut self,
        resolved: &phux_config::keybind::ResolvedAction,
    ) -> Result<bool, AttachError> {
        self.run_resolved_from(resolved, phux_plugin::ActionSource::Tui)
            .await
    }

    pub(super) async fn run_resolved_from(
        &mut self,
        resolved: &phux_config::keybind::ResolvedAction,
        source: phux_plugin::ActionSource,
    ) -> Result<bool, AttachError> {
        // Built-in actions first dismiss the floating overlay; for
        // `kill-pane` that is the whole action. An extension must not kill a
        // floating terminal as an implicit side effect of invocation, nor a
        // pick answer the popup it answers.
        let extension = resolved.action == phux_config::plugin::actions::PLUGIN_ACTION_NAME;
        let dismissed = if extension
            || matches!(
                resolved.action.as_str(),
                "command-palette" | "extension-health" | "copy-text" | "answer-pick"
            ) {
            false
        } else {
            self.dismiss_floating().await?
        };
        if dismissed && resolved.action == "kill-pane" {
            return Ok(true);
        }
        if self.block_for_arrangement(&resolved.action) {
            return Ok(dismissed);
        }
        self.ctx.plugin_action_source = source;
        let focused = if extension {
            crate::attach::floating::paint_focus(self.panes, self.focused_resource.as_ref())
        } else {
            self.focused_resource.as_ref()
        };
        let mut effects = run_action(resolved, self.ctx, focused, self.panes);
        self.ctx.plugin_action_source = phux_plugin::ActionSource::Tui;
        let scroll = effects.scroll_viewport.take();
        let answered = match effects.answer_ask.take() {
            Some(reply) => self.answer_ask(reply).await?,
            None => false,
        };
        let changed = apply_action_effects(
            effects,
            self.out,
            self.conn,
            self.ctx,
            self.focused_resource,
            self.panes,
        )
        .await?;
        let scrolled = scroll.is_some_and(|delta| {
            scroll_focused_pane_viewport(
                self.ctx.engine_kernel,
                self.panes,
                self.focused_resource.as_ref(),
                delta,
            )
        });
        Ok(changed || scrolled || dismissed || answered)
    }

    /// Type a question's answer (one paste, then Enter) and withdraw the
    /// question; the pane stops asking here at once. True: chrome changed.
    async fn answer_ask(
        &mut self,
        reply: super::super::effects::AskReply,
    ) -> Result<bool, AttachError> {
        if !self.conn.can_route_terminal(&reply.pane) {
            let _ = crate::attach::actions::write_bell(self.out);
            return Ok(false);
        }
        for event in reply
            .text
            .as_deref()
            .map_or_else(Vec::new, phux_client::ask::answer_events)
        {
            self.conn
                .send(&event.into_frame(reply.pane.clone()))
                .await?;
        }
        let request_id = self.ctx.take_request_id();
        self.conn
            .send(&phux_protocol::wire::frame::FrameKind::Command {
                request_id,
                command: phux_protocol::wire::frame::Command::ReportAsked {
                    terminal_id: reply.pane.clone(),
                    id: reply.id,
                    question: String::new(),
                    suggestions: Vec::new(),
                    elapsed_seconds: None,
                    resource: None,
                },
            })
            .await?;
        Ok(self.panes.get_mut(&reply.pane).is_some_and(|slot| {
            slot.ask = None;
            std::mem::take(&mut slot.attention)
        }))
    }

    fn block_for_arrangement(&mut self, action: &str) -> bool {
        if !self.ctx.layout_read_complete && edits_workspace(action) {
            tracing::info!(
                action,
                reason = "layout read fence",
                "arrangement save skipped"
            );
            return true;
        }
        // #1475: hold hidden-view edits until the stored layout is adopted.
        if defers_for_layout_read(action, self.ctx) {
            self.defer_arrangement_edit(action);
            return true;
        }
        false
    }
    /// Resolver intercept: a chord that resolves runs its action and is
    /// not forwarded to the pane.
    pub(super) async fn intercept_chord(
        &mut self,
        ev: &InputEvent,
    ) -> Result<StageOutcome, AttachError> {
        let InputEvent::Key(key_event) = ev else {
            return Ok(StageOutcome::PASS);
        };
        let Some(outcome) = consume_chord(self.ctx.resolver, key_event) else {
            return Ok(StageOutcome::PASS);
        };
        match outcome {
            // Still waiting on the next chord in a multi-chord
            // sequence, or an exclusive key mode ate the key: absorb it.
            ChordOutcome::Partial | ChordOutcome::Swallowed => Ok(StageOutcome::CONSUMED),
            ChordOutcome::Resolved(resolved) => {
                let layout_changed = self
                    .run_resolved_from(&resolved, phux_plugin::ActionSource::TuiKey)
                    .await?;
                Ok(StageOutcome::consumed(layout_changed))
            }
        }
    }
}
