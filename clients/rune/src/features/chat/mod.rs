//! An agent read as a conversation on the phone: the `phux.transcript/v1`
//! entries its hooks publish (`provider_raw` records on its `AgentSession`),
//! drawn in place of its terminal while the person flips the pane to Chat.
//!
//! Terminal stays the default. A pane whose agent published no entries
//! offers no switch. Replies go through the phone composer, and the pane's
//! question keeps its own card, so neither has a second delivery path.

use std::collections::{HashMap, HashSet};

use phux_client_core::session::agent_stream::AgentEventRecord;
use phux_client_core::session::agent_transcript::TranscriptEntry;
use phux_client_runtime::control::{AgentRecordMode, Event};
use phux_protocol::ids::ResourceId;
use rune::El;

use crate::conversation::keep;
use crate::desk::Desk;
use crate::ui::conversation;
use crate::ui::tokens::Tokens;

#[cfg(test)]
mod tests;

pub(crate) struct Hooks;

impl super::Feature for Hooks {
    fn event(&self, desk: &mut Desk, event: &Event) -> bool {
        let namespace = desk.connection.namespace();
        desk.features.chat.apply(namespace, event)
    }

    fn conversation(&self, desk: &Desk, id: &ResourceId) -> bool {
        shown(desk, id).is_some()
    }

    fn pane(&self, desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
        Some(conversation::log(
            desk,
            &format!("chat-{id}"),
            shown(desk, id)?,
            t,
        ))
    }

    fn titlebar(&self, desk: &Desk, t: &Tokens) -> Option<El> {
        desk.phone.as_ref()?;
        let id = desk.shown_resource()?;
        log(desk, id)?;
        let on = desk.features.chat.on.contains(id);
        let id = id.clone();
        Some(conversation::switch(
            desk,
            on,
            move |d| d.features.chat.toggle(&id),
            t,
        ))
    }
}

/// What the window keeps of the transcripts of the connection it shows.
#[derive(Debug, Default)]
pub(crate) struct Chat {
    /// The connection the logs came from; a successor starts empty.
    namespace: u64,
    /// Each agent session's entries, by the session's resource.
    logs: HashMap<ResourceId, Log>,
    /// Terminals the person flipped to Chat.
    on: HashSet<ResourceId>,
    /// Counts publications, so a terminal reads its latest session.
    clock: u64,
}

#[derive(Debug)]
struct Log {
    parent: ResourceId,
    entries: Vec<TranscriptEntry>,
    touched: u64,
}

impl Chat {
    /// Fold one event in; true when anything drawn may have changed.
    pub(crate) fn apply(&mut self, namespace: u64, event: &Event) -> bool {
        if namespace != self.namespace {
            *self = Self {
                namespace,
                ..Self::default()
            };
        }
        match event {
            Event::AgentPublication {
                publication,
                session,
            } => {
                let Some(parent) = &session.parent else {
                    return false;
                };
                let mut entries = publication
                    .records
                    .iter()
                    .filter_map(AgentEventRecord::transcript_entry)
                    .peekable();
                let replace = publication.mode == AgentRecordMode::Replace;
                let id = &publication.resource_id;
                if entries.peek().is_none() && !(replace && self.logs.contains_key(id)) {
                    return false;
                }
                self.clock += 1;
                let log = self.logs.entry(id.clone()).or_insert_with(|| Log {
                    parent: parent.clone(),
                    entries: Vec::new(),
                    touched: 0,
                });
                log.touched = self.clock;
                if replace {
                    log.entries.clear();
                }
                keep(&mut log.entries, entries);
                true
            }
            Event::AgentSessionClosed { terminal_id, .. } => {
                self.logs.remove(terminal_id).is_some()
            }
            _ => false,
        }
    }

    /// The latest session on `terminal` that published any entries.
    fn log(&self, terminal: &ResourceId) -> Option<&[TranscriptEntry]> {
        self.logs
            .values()
            .filter(|log| &log.parent == terminal && !log.entries.is_empty())
            .max_by_key(|log| log.touched)
            .map(|log| log.entries.as_slice())
    }

    pub(crate) fn toggle(&mut self, terminal: &ResourceId) {
        if !self.on.remove(terminal) {
            self.on.insert(terminal.clone());
        }
    }
}

/// `terminal`'s entries while the phone reads it as a conversation.
fn shown<'a>(desk: &'a Desk, terminal: &ResourceId) -> Option<&'a [TranscriptEntry]> {
    let on = desk.phone.is_some() && desk.features.chat.on.contains(terminal);
    on.then(|| log(desk, terminal)).flatten()
}

fn log<'a>(desk: &'a Desk, terminal: &ResourceId) -> Option<&'a [TranscriptEntry]> {
    let chat = &desk.features.chat;
    (chat.namespace == desk.connection.namespace())
        .then(|| chat.log(terminal))
        .flatten()
}
