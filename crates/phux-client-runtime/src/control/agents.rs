//! Agent-event folding and topology-driven terminal closure.
//! The runtime's own `AgentSession` subscriptions are in `sessions`.

mod sessions;

use super::subscriptions::{KERNEL_KNOWN, Origin};
use super::{AgentEvent, ControlError, ControlPlane, EngineEvent, Event, ResourceId, ResourceKind};
pub(super) use sessions::AgentSubscription;

impl ControlPlane {
    pub(super) fn agent_event(
        &mut self,
        terminal: Option<ResourceId>,
        event: AgentEvent,
    ) -> Result<(), ControlError> {
        self.observe_roster_event(&event);
        self.observe_approval_event(&event);
        let event = match event {
            AgentEvent::NativeAgentResult {
                agent_session_id,
                operation_id,
                disposition,
                detail,
            } => {
                self.push_event(Event::NativeAgentResult {
                    agent_session_id,
                    operation_id,
                    disposition,
                    detail,
                });
                return Ok(());
            }
            // Only a connection that offered its ssh-agent is sent these;
            // the caller that offered answers them (`forward::agent_reply`).
            // Likewise the listener events, only to the listener's owner
            // (`forward::stopped_listener`).
            event @ (AgentEvent::SshAgentRequest { .. }
            | AgentEvent::ForwardAccepted { .. }
            | AgentEvent::ForwardStopped { .. }) => {
                self.push_event(Event::Frame(Box::new(super::FrameKind::Event {
                    terminal,
                    event,
                    stamp: None,
                })));
                return Ok(());
            }
            AgentEvent::Clipboard { text } => {
                if let Some(terminal_id) = terminal {
                    self.clipboard_request(terminal_id, text);
                }
                return Ok(());
            }
            AgentEvent::OpenUrl { id, url } => {
                if let Some(terminal_id) = terminal {
                    self.push_event(Event::OpenUrl {
                        terminal_id,
                        id,
                        url,
                    });
                }
                return Ok(());
            }
            event => event,
        };
        // Server-scoped events carry no terminal; the server always scopes
        // the kinds this build folds.
        let Some(terminal_id) = terminal else {
            return Ok(());
        };
        if let AgentEvent::ResourceSpawned {
            kind: ResourceKind::Terminal,
            ..
        } = &event
            && self.options.auto_attach_foreign_spawns
        {
            self.pick_up_foreign_spawn(&terminal_id);
        }
        // The kernel folds the process-exit bookkeeping (a retained
        // resource, ADR-0124) for terminals it knows; every other kind is
        // projected here directly.
        if self.kernel_knows(&terminal_id)
            && let Some(engine) = &self.engine
        {
            match engine.apply(EngineEvent::Agent {
                terminal_id: terminal_id.clone(),
                event: event.clone(),
            }) {
                Ok(outcome) => self.process_outcome(outcome, false)?,
                Err(error) => return Err(ControlError::Protocol(error.to_string())),
            }
        }
        self.fold_agent_event(terminal_id, event);
        Ok(())
    }

    pub(super) fn kernel_knows(&self, terminal_id: &ResourceId) -> bool {
        self.subscriptions.has_any(terminal_id, KERNEL_KNOWN)
    }

    /// A terminal spawned by another client has no output pump on this
    /// connection: attach it on the live socket and refresh the topology
    /// so it gets its window and session context.
    pub(super) fn pick_up_foreign_spawn(&mut self, terminal_id: &ResourceId) {
        let already_admitted = self
            .subscriptions
            .has_any(terminal_id, &[Origin::OwnSpawn, Origin::AttachResource])
            || self.engine.as_ref().is_some_and(|engine| {
                engine.has_projection(terminal_id) || engine.is_closed(terminal_id)
            });
        if already_admitted {
            return;
        }
        self.attach_terminal(terminal_id);
        self.queue_refresh_topology();
    }

    pub(super) fn fold_agent_event(&mut self, terminal_id: ResourceId, event: AgentEvent) {
        match event {
            AgentEvent::Bell => self.push_event(Event::Bell { terminal_id }),
            AgentEvent::TitleChanged { title } => {
                if let Some(relabel) = self.relabel_in_flight(&terminal_id) {
                    relabel.title = Some(title.clone());
                }
                if let Some(topology) = self.topology.as_mut() {
                    topology.retitle(&terminal_id, &title);
                }
                self.push_event(Event::TitleChanged { terminal_id, title });
            }
            AgentEvent::ResourceSpawned {
                kind: ResourceKind::Terminal,
                ..
            } => self.push_event(Event::PaneSpawned { terminal_id }),
            AgentEvent::ResourceClosed { exit_status } => {
                self.close_pane(
                    &terminal_id,
                    exit_status,
                    None,
                    phux_protocol::wire::frame::CloseReason::Unknown,
                );
            }
            AgentEvent::Dirty => self.push_event(Event::OutputStarted { terminal_id }),
            AgentEvent::Idle => self.push_event(Event::OutputSettled { terminal_id }),
            AgentEvent::Asked {
                id,
                question,
                suggestions,
                elapsed_seconds,
                resource,
            } => {
                self.roster.question_reads.remove(&terminal_id);
                let suggestions = phux_protocol::text::plain_answers(suggestions);
                if !self.confirm_question(&terminal_id, &id, &question, &suggestions) {
                    self.forget_question(&terminal_id);
                    self.live_asks.insert(
                        terminal_id.clone(),
                        super::answer::HeldAsk {
                            id: id.clone(),
                            question: question.clone(),
                            suggestions: suggestions.clone(),
                            confirmed: true,
                            withdraw_on_confirmation: false,
                        },
                    );
                }
                self.push_event(Event::AgentAsked {
                    terminal_id,
                    question_id: id,
                    text: question,
                    suggestions,
                    waiting_seconds: elapsed_seconds,
                    resource,
                });
            }
            AgentEvent::CommandStarted => {
                self.command_states.insert(terminal_id.clone(), true);
                self.push_event(Event::CommandStarted { terminal_id });
            }
            AgentEvent::CommandFinished { exit_code } => {
                self.command_states.insert(terminal_id.clone(), false);
                self.push_event(Event::CommandFinished {
                    terminal_id,
                    exit_code,
                });
            }
            AgentEvent::CwdChanged { cwd } => {
                if let Some(relabel) = self.relabel_in_flight(&terminal_id) {
                    relabel.cwd = Some(cwd.clone());
                }
                if let Some(pane) = self
                    .topology
                    .as_mut()
                    .and_then(|topology| topology.pane_mut(&terminal_id))
                {
                    pane.cwd = Some(cwd.clone());
                }
                self.push_event(Event::CwdChanged { terminal_id, cwd });
            }
            // Every broadcast restates the holder, so a consumer
            // never has to infer the wheel from dropped input. The exit it
            // may also carry is the kernel's to report.
            AgentEvent::TerminalControl {
                input_holder,
                action,
                ..
            } => self.push_event(Event::InputHolderChanged {
                terminal_id,
                holder: input_holder,
                mine: input_holder.is_some() && input_holder == self.own_client_id,
                action,
            }),
            // Supervisory, unknown, and non-Terminal spawns: forward-compat
            // skip.
            _ => {}
        }
    }

    /// Apply a terminal's closure to the topology and correlations.
    /// Idempotent: the first application removes the entry.
    pub(super) fn close_pane(
        &mut self,
        terminal_id: &ResourceId,
        exit_status: Option<i32>,
        signal: Option<i32>,
        reason: phux_protocol::wire::frame::CloseReason,
    ) -> bool {
        if self.clipboard_focus.as_ref() == Some(terminal_id) {
            self.clipboard_focus = None;
            self.events
                .retain(|event| !matches!(event, Event::ClipboardWrite { .. }));
            self.clipboard_event_bytes = 0;
        }
        self.forget_agent_metadata(terminal_id);
        self.forget_question(terminal_id);
        self.pane_shells.remove(terminal_id);
        self.command_states.remove(terminal_id);
        self.listings.forget(terminal_id);
        let was_known = self
            .subscriptions
            .has_any(terminal_id, &[Origin::OwnSpawn, Origin::AttachResource])
            || self
                .topology
                .as_ref()
                .is_some_and(|topology| topology.pane(terminal_id).is_some());
        self.subscriptions
            .remove(terminal_id, Origin::AttachResource);
        self.preserve_terminal_geometry.remove(terminal_id);
        self.terminal_roles.remove(terminal_id);
        self.geometry_bootstrapped.remove(terminal_id);
        self.subscriptions
            .remove_all(terminal_id, &[Origin::OwnSpawn, Origin::AgentDeclared]);
        // Whatever its kind, a closed resource leaves every listing.
        if let Some(topology) = self.topology.as_mut() {
            topology.forget(terminal_id);
        }
        // A subscribed agent stream ends as itself, never as a pane.
        // Retire delivery even when this id was not a runtime subscription,
        // so a close cannot replay a leased or held publication later.
        if self.end_agent_subscription(terminal_id) {
            return true;
        }
        let _ = self.agent_delivery.retire(terminal_id);
        let reports = self
            .input_replay
            .retire_terminal(terminal_id, "terminal closed");
        self.publish_replay_reports(reports, None);
        self.delivery_fences.remove(terminal_id);
        if was_known {
            self.push_event(Event::TerminalClosed {
                terminal_id: terminal_id.clone(),
                exit_status,
                signal,
                reason,
            });
        }
        was_known
    }
}
