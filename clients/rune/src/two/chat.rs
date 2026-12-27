//! What the agent in the block on screen said, as its hooks tell the server.
//! It stands in a session of its own (`phux.agent`), which is bound to the
//! block that the agent runs in, of whatever kind that is.

use std::collections::BTreeSet;

use phux_client::blocks::State;
use phux_client_core::blocks::SessionView;
use phux_client_core::session::agent_stream::AgentEventRecord;
use phux_client_core::session::agent_transcript::TranscriptEntry;
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::Change;
use phux_protocol::v2::agent::{CREATOR, Detail, PAGE, Page, READ, READ_ARGS, RECORDED, Read};
use phux_protocol::v2::server::ToClient;

use super::{Two, block_key, block_ref};
use crate::features::chat;

/// The session of the agent that is on the screen, as far as it was read.
#[derive(Debug, Default)]
pub(crate) struct Chat {
    /// The block that the session is.
    of: Option<BlockKey>,
    entries: Vec<TranscriptEntry>,
    /// The number of the last record that was read.
    last: Option<u64>,
    asked: Option<u32>,
    /// Something came that does not follow on what is here.
    has_more: bool,
    /// The blocks that the person reads as a conversation.
    on: BTreeSet<BlockKey>,
}

/// The session of the agent in `block`: the newest, and one that is over only
/// when there is no other.
fn session_in(view: &SessionView, block: BlockKey) -> Option<BlockKey> {
    let bound = view.blocks().filter(|session| {
        session.bound_to == Some(block) && session.made_by.creator.as_str() == CREATOR
    });
    let is_over = |session: BlockKey| {
        let status = view.live_of(session)?.status.as_ref()?;
        let detail = serde_json::from_value::<Detail>(status.detail.clone()?).ok()?;
        Some(detail.over)
    };
    let newest = bound.max_by_key(|session| {
        let runs = !is_over(session.key).unwrap_or(false);
        (runs, session.created, session.key)
    });
    newest.map(|session| session.key)
}

impl Two {
    /// Follow the agent of the block on the screen.
    pub(super) fn follow_chat(&mut self) {
        let block = self.pane.as_ref().map(|pane| pane.block);
        let of = block.and_then(|block| self.look(|view, _| session_in(view, block))?);
        if self.chat.of != of {
            self.chat = Chat {
                of,
                on: std::mem::take(&mut self.chat.on),
                ..Chat::default()
            };
            self.read_chat();
        }
    }

    /// Read what came after the last. Nobody asked for it by hand: one that
    /// can't be read is not there.
    pub(super) fn read_chat(&mut self) {
        let (State::Here(welcome), Some(of)) = (self.computer.state(), self.chat.of) else {
            return;
        };
        let after = self.chat.last;
        let tail = after.is_none().then_some(chat::KEEP as u64);
        let read = serde_json::to_vec(&Read { after, tail }).unwrap_or_default();
        let to = wire::Target::Block(block_ref(welcome.host, of));
        self.chat.has_more = false;
        self.chat.asked = self
            .computer
            .read(to, READ, wire::Opaque::new(READ_ARGS, read));
    }

    /// Take some records. `false`: the message is about something else.
    pub(super) fn hear_chat(&mut self, message: &ToClient) -> bool {
        match message {
            ToClient::EventSent(event) => self.hear_record(event),
            ToClient::BlockResult(answer) if self.chat.asked == Some(answer.request_id) => {
                self.chat.asked = None;
                let page = &answer.result;
                if page.format == PAGE
                    && let Ok(page) = serde_json::from_slice::<Page>(&page.bytes)
                {
                    self.take_page(page);
                }
                true
            }
            ToClient::Failed(failed)
                if failed.request_id.is_some() && self.chat.asked == failed.request_id =>
            {
                self.chat.asked = None;
                true
            }
            _ => false,
        }
    }

    fn take_page(&mut self, page: Page) {
        let last = self.chat.last.max(Some(page.before));
        self.chat.last = last;
        for record in page.records {
            if let Ok(record) = serde_json::from_value(record) {
                self.chat.take(&record);
            }
        }
        // One that brought nothing new would ask for ever.
        if (page.more || self.chat.has_more) && self.chat.last != last {
            self.read_chat();
        }
    }

    fn hear_record(&mut self, event: &wire::server::EventSent) -> bool {
        let is_ours = |block: &wire::BlockKey| self.chat.of.map(block_key) == Some(*block);
        let known = event.event.change.known();
        let record = match known {
            Some(Change::Custom { block, name }) if is_ours(block) && name == RECORDED => {
                let body = event.body.as_ref();
                body.and_then(|body| serde_json::from_slice::<AgentEventRecord>(&body.bytes).ok())
            }
            Some(Change::Missed) => None,
            _ => return false,
        };
        let next = self.chat.last.map(|last| last + 1);
        match record {
            _ if self.chat.asked.is_some() => self.chat.has_more = true,
            Some(record) if Some(record.seq) == next => self.chat.take(&record),
            _ => self.read_chat(),
        }
        true
    }

    /// What was said in the block on the screen, while there is any of it.
    pub(crate) fn chat(&self) -> Option<&[TranscriptEntry]> {
        let entries = self.chat.entries.as_slice();
        (!entries.is_empty()).then_some(entries)
    }

    /// Whether the person reads the block on the screen as a conversation.
    pub(crate) fn reads_chat(&self) -> bool {
        let block = self.pane.as_ref().map(|pane| pane.block);
        block.is_some_and(|block| self.chat.on.contains(&block)) && self.chat().is_some()
    }

    /// Between the conversation and what the block shows.
    pub(crate) fn toggle_chat(&mut self) {
        let Some(block) = self.pane.as_ref().map(|pane| pane.block) else {
            return;
        };
        if !self.chat.on.remove(&block) {
            self.chat.on.insert(block);
        }
    }
}

impl Chat {
    fn take(&mut self, record: &AgentEventRecord) {
        self.last = self.last.max(Some(record.seq));
        chat::keep(&mut self.entries, record.transcript_entry());
    }

    /// The connection is another: ask again for what came meanwhile.
    pub(super) const fn forget_asked(&mut self) {
        self.asked = None;
    }
}
