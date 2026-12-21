//! What a connection's news means for the writing state: prompts taken or
//! refused, requests raised and settled, Stop answered.

use opencode_kit::client::{Incoming, TicketKind};
use opencode_kit::model::Pending;
use opencode_kit::wire_error::WireError;
use serde_json::Value;

mod failure;
use failure::{failed_prompt, reason, restore};

use super::{Compose, Outgoing};

impl Compose {
    /// A removed endpoint can no longer confirm a write. Keep confirmed
    /// queue state; return an uncertain prompt only to an untouched draft.
    pub(in crate::features::opencode) fn recover_lost_receipts(
        &mut self,
        live: &super::super::live::Live,
    ) -> bool {
        let before = (
            self.outgoing.len(),
            self.running_commands.len(),
            self.stopping.len(),
            self.replying.len(),
        );
        self.outgoing.retain(|session, outgoing| {
            let Outgoing::Sending {
                id,
                lane,
                text,
                files,
                ..
            } = outgoing
            else {
                return true;
            };
            if live.has_receipt_lane(lane) {
                return true;
            }
            restore(
                &mut self.drafts,
                &mut self.attached,
                session,
                text,
                std::mem::take(files),
            );
            self.picks.failed(id);
            self.unconfirmed.insert(session.clone());
            false
        });
        self.running_commands.retain(|id, cmd| {
            if live.has_receipt_lane(&cmd.lane) {
                return true;
            }
            restore(
                &mut self.drafts,
                &mut self.attached,
                &cmd.session,
                &cmd.text,
                std::mem::take(&mut cmd.files),
            );
            self.picks.failed(id);
            self.status.remove(&cmd.session);
            self.unconfirmed.insert(cmd.session.clone());
            false
        });
        self.stopping.retain(|_, lane| live.has_receipt_lane(lane));
        self.replying.retain(|_, lane| live.has_receipt_lane(lane));
        before
            != (
                self.outgoing.len(),
                self.running_commands.len(),
                self.stopping.len(),
                self.replying.len(),
            )
    }

    /// Drop what came through another phux connection on the same machine:
    /// committed drafts and files stay, but focus and preedit do not. An
    /// unconfirmed attempt can be restored to an empty draft, never replayed.
    pub(in crate::features::opencode) fn forget(&mut self) {
        let mut drafts = std::mem::take(&mut self.drafts);
        for edit in drafts.values_mut() {
            edit.focused = false;
            edit.cancel_composition();
        }
        let mut attached = std::mem::take(&mut self.attached);
        let mut unconfirmed = std::mem::take(&mut self.unconfirmed);
        for (session, outgoing) in std::mem::take(&mut self.outgoing) {
            let Outgoing::Sending { text, files, .. } = outgoing else {
                continue;
            };
            restore(&mut drafts, &mut attached, &session, &text, files);
            unconfirmed.insert(session);
        }
        for (_, cmd) in std::mem::take(&mut self.running_commands) {
            restore(
                &mut drafts,
                &mut attached,
                &cmd.session,
                &cmd.text,
                cmd.files,
            );
            unconfirmed.insert(cmd.session);
        }
        *self = Self {
            drafts,
            next_request_generation: self.next_request_generation,
            attached,
            unconfirmed,
            ..Self::default()
        };
    }

    /// Drop everything, including unsent drafts, attachments, and in-flight
    /// file reads: the window left this machine for another, so nothing may
    /// carry over by native session id.
    pub(in crate::features::opencode) fn forget_machine(&mut self) {
        *self = Self {
            next_request_generation: self.next_request_generation,
            ..Self::default()
        };
    }

    /// Whether `session` is `top` or a subagent somewhere under it.
    pub(super) fn under(&self, session: &str, top: &str) -> bool {
        let mut at = Some(session);
        for _ in 0..32 {
            match at {
                Some(x) if x == top => return true,
                Some(x) => at = self.parents.get(x).and_then(Option::as_deref),
                None => return false,
            }
        }
        false
    }

    /// Whether a Stop went to `session` and OpenCode hasn't said how it went.
    pub(in crate::features::opencode) fn stopping(&self, session: &str) -> bool {
        self.stopping.contains_key(session)
    }

    /// What `session`'s run waits on the person for: a permission or an
    /// answer, its subagents' included.
    pub(in crate::features::opencode) fn waiting(
        &self,
        session: &str,
    ) -> Option<session_view::working::Waiting> {
        let p = self
            .pending
            .iter()
            .find(|p| self.under(p.session(), session))?;
        Some(match p {
            Pending::Permission { .. } => session_view::working::Waiting::Approval,
            Pending::Form { .. } => session_view::working::Waiting::Answer,
        })
    }

    /// Note a request OpenCode raised, unless its answer already went.
    fn add(&mut self, p: Pending) -> bool {
        if self.pending.iter().any(|q| q.id() == p.id()) {
            return false;
        }
        self.next_request_generation += 1;
        self.request_generations
            .insert(p.id().to_owned(), self.next_request_generation);
        self.dock_context = self.next_request_generation.to_string();
        self.pending.push(p);
        true
    }

    /// A request OpenCode settled, here or anywhere else.
    fn settle(&mut self, id: &str) -> bool {
        let before = self.pending.len();
        self.pending.retain(|p| p.id() != id);
        self.request_generations.remove(id);
        self.replying.remove(id);
        self.dock.forget(id);
        before != self.pending.len()
    }

    /// Fold what a connection heard into the writing state. True when
    /// anything drawn may have changed.
    pub(in crate::features::opencode) fn hear(
        &mut self,
        heard: &Incoming,
        generation: u64,
        busy: impl Fn(&str) -> bool,
    ) -> bool {
        match heard {
            Incoming::Info(info) => {
                self.parents.insert(
                    info.id.to_string(),
                    info.parent.as_deref().map(str::to_owned),
                );
                let cleared = self.status.remove(info.id.as_str()).is_some();
                self.picks.info(info) | cleared
            }
            Incoming::Pending {
                session,
                permissions,
                forms,
                ..
            } => self.reread(session, permissions, forms),
            Incoming::Event { ty, data } => self.event(ty, data, generation),
            Incoming::PromptAccepted { session, id } => {
                self.picks.accepted(id);
                let cleared_cmd = self
                    .running_commands
                    .get(id)
                    .is_some_and(|c| c.lane.generation == generation)
                    && self.running_commands.remove(id).is_some();
                if cleared_cmd {
                    self.status.remove(session);
                }
                self.accepted(session, id, generation, busy(session)) | cleared_cmd
            }
            Incoming::SendFailed { session, id, error } => {
                self.picks.failed(id);
                if self
                    .running_commands
                    .get(id)
                    .is_some_and(|c| c.lane.generation == generation)
                    && let Some(cmd) = self.running_commands.remove(id)
                {
                    self.status.remove(&cmd.session);
                    let back = restore(
                        &mut self.drafts,
                        &mut self.attached,
                        &cmd.session,
                        &cmd.text,
                        cmd.files,
                    );
                    let why = failed_prompt(error, back);
                    self.outgoing.insert(cmd.session, Outgoing::Failed { why });
                    return true;
                }
                self.send_failed(session, id, generation, error)
            }
            Incoming::RequestReplied(id) => self.request_replied(id, generation),
            Incoming::InterruptAcknowledged { session, .. } => {
                self.stop_answered(session, generation)
            }
            // A tracked Stop settles here, a refusal included.
            Incoming::Settled {
                ticket,
                result: Ok(_),
            } if ticket.kind == TicketKind::Stop => self.stop_answered(&ticket.session, generation),
            Incoming::Settled {
                ticket,
                result: Err(error),
            } if ticket.kind == TicketKind::Stop => self.write_failed(error, generation),
            Incoming::Failed(error) if error.method != "GET" => {
                self.write_failed(error, generation)
            }
            _ => false,
        }
    }

    /// A fresh read of `session`'s open requests: what it lists replaces
    /// what was held for it. A read that failed changes nothing.
    fn reread(
        &mut self,
        session: &str,
        permissions: &Result<Vec<Pending>, WireError>,
        forms: &Result<Vec<Pending>, WireError>,
    ) -> bool {
        let mut changed = false;
        for (read, form) in [(permissions, false), (forms, true)] {
            let Ok(listed) = read else { continue };
            let gone: Vec<String> = self
                .pending
                .iter()
                .filter(|p| p.session() == session && matches!(p, Pending::Form { .. }) == form)
                .filter(|p| !listed.iter().any(|l| l.id() == p.id()))
                .map(|p| p.id().to_owned())
                .collect();
            for id in gone {
                changed |= self.settle(&id);
            }
            for p in listed {
                changed |= self.add(p.clone());
            }
        }
        changed
    }

    fn event(&mut self, ty: &str, data: &Value, generation: u64) -> bool {
        match ty {
            "permission.asked" => {
                opencode_kit::model::parse_permission(data).is_some_and(|p| self.add(p))
            }
            "form.created" => opencode_kit::model::parse_form(data).is_some_and(|p| self.add(p)),
            "permission.replied" => data["requestID"].as_str().is_some_and(|id| self.settle(id)),
            "form.replied" | "form.cancelled" => {
                let id = data["id"].as_str().or_else(|| data["form"]["id"].as_str());
                id.is_some_and(|id| self.settle(id))
            }
            "session.agent.selected" | "session.model.selected" => self.picks.selected(ty, data),
            "command.updated" | "agent.updated" | "model.updated" | "provider.updated" => {
                let dir = data["location"]["directory"]
                    .as_str()
                    .or_else(|| data["directory"].as_str());
                self.picks.invalidate_catalog(dir);
                true
            }
            "session.compaction.started" | "session.compaction.succeeded" | "session.updated" => {
                data["sessionID"]
                    .as_str()
                    .is_some_and(|id| self.status.remove(id).is_some())
            }
            "session.inbox.enqueued" => self.inbox(data, true, generation),
            "session.inbox.delivered" | "session.inbox.cancelled" => {
                self.inbox(data, false, generation)
            }
            "session.execution.succeeded"
            | "session.execution.failed"
            | "session.execution.interrupted" => data["sessionID"]
                .as_str()
                .is_some_and(|id| self.stop_answered(id, generation)),
            _ => false,
        }
    }

    /// The session's inbox took (`queued`) or let go of one of its prompts.
    fn inbox(&mut self, data: &Value, queued: bool, generation: u64) -> bool {
        let Some(session) = data["sessionID"].as_str() else {
            return false;
        };
        let item = data["inboxID"].as_str().or_else(|| data["id"].as_str());
        let ours = match self.outgoing.get(session) {
            Some(Outgoing::Sending { id, lane, .. }) if lane.generation == generation => {
                Some(id.clone())
            }
            Some(Outgoing::Queued { id }) => Some(id.clone()),
            _ => None,
        };
        let Some(id) = ours.filter(|id| item.is_none_or(|item| item == id)) else {
            return false;
        };
        if queued {
            self.outgoing
                .insert(session.to_owned(), Outgoing::Queued { id });
        } else {
            self.outgoing.remove(session);
        }
        true
    }

    fn accepted(&mut self, session: &str, id: &str, generation: u64, busy: bool) -> bool {
        match self.outgoing.get(session) {
            Some(Outgoing::Sending {
                id: sent,
                lane,
                busy: was,
                ..
            }) if sent == id && lane.generation == generation => {
                if *was || busy {
                    let id = id.to_owned();
                    self.outgoing
                        .insert(session.to_owned(), Outgoing::Queued { id });
                } else {
                    self.outgoing.remove(session);
                }
                true
            }
            _ => false,
        }
    }

    fn send_failed(&mut self, session: &str, id: &str, generation: u64, error: &WireError) -> bool {
        let (text, files) = match self.outgoing.get(session) {
            Some(Outgoing::Sending {
                id: sent,
                lane,
                text,
                files,
                ..
            }) if sent == id && lane.generation == generation => (text.clone(), files.clone()),
            // A late failure for a prompt OpenCode already took into its
            // inbox: the queue stands, and the attempt was never refused.
            Some(Outgoing::Queued { id: sent }) if sent == id => return false,
            _ => return false,
        };
        // A prompt that may not have gone goes back only onto an untouched
        // composer, and is never sent again on its own.
        let back = restore(&mut self.drafts, &mut self.attached, session, &text, files);
        let why = failed_prompt(error, back);
        self.outgoing
            .insert(session.to_owned(), Outgoing::Failed { why });
        true
    }

    /// A dock answer or a Stop that OpenCode didn't take: its request
    /// takes answers again (or is gone, when OpenCode no longer has it),
    /// and the pane says why.
    fn write_failed(&mut self, error: &WireError, generation: u64) -> bool {
        let session = self
            .stopping
            .iter()
            .find(|(s, lane)| {
                lane.generation == generation && error.path.contains(&format!("/{s}/interrupt"))
            })
            .map(|(session, _)| session.clone());
        if let Some(session) = session {
            self.stopping.remove(&session);
            let why = format!("OpenCode didn't stop the run: {}.", reason(error));
            self.note.insert(session, why);
            return true;
        }
        if let Some(rest) = error.path.strip_prefix("/api/session/")
            && let Some(session) = rest.split(['/', '?']).next().filter(|s| !s.is_empty())
            && (error.path.contains("/compact") || error.method == "PATCH")
        {
            self.status.remove(session);
            let what = if error.path.contains("/compact") {
                "compact the session"
            } else {
                "update the session"
            };
            self.note.insert(
                session.to_owned(),
                format!("OpenCode couldn't {what}: {}.", reason(error)),
            );
            return true;
        }
        if error.path.contains("/api/location/reload") {
            let targets: Vec<String> = self.status.keys().cloned().collect();
            let why = format!("OpenCode couldn't reload configuration: {}.", reason(error));
            for session in targets {
                self.status.remove(&session);
                self.note.insert(session, why.clone());
            }
            return true;
        }
        let Some(id) = self
            .replying
            .iter()
            .find(|(id, lane)| lane.generation == generation && error.path.contains(id.as_str()))
            .map(|(id, _)| id.clone())
        else {
            return false;
        };
        self.replying.remove(&id);
        let session = self
            .pending
            .iter()
            .find(|p| p.id() == id)
            .map(|p| p.session().to_owned());
        if error.status() == Some(404) {
            self.settle(&id);
        }
        if let Some(session) = session {
            let why = format!("OpenCode didn't take that answer: {}.", reason(error));
            self.note.insert(session, why);
        }
        true
    }

    fn stop_answered(&mut self, session: &str, generation: u64) -> bool {
        self.stopping
            .get(session)
            .is_some_and(|lane| lane.generation == generation)
            && self.stopping.remove(session).is_some()
    }

    /// HTTP reply for a permission or form succeeded: settle it cleanly if the
    /// reply belonged to `generation`, so a missed SSE confirmation cannot
    /// leave the approval dock stuck busy.
    fn request_replied(&mut self, id: &str, generation: u64) -> bool {
        if self
            .replying
            .get(id)
            .is_some_and(|lane| lane.generation == generation)
        {
            return self.settle(id);
        }
        false
    }
}
