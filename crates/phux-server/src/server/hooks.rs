//! What a hook hears of a 2.0 server, in the names and words it has on 1.x.
//!
//! It is made of the changes that a client gets which follows everything, and
//! of nothing else. So no part of the server has to think of hooks, and a
//! block of any kind gives them: "pane" is only what 1.x called it.

use std::collections::BTreeMap;

use phux_core::block::Model;
use phux_protocol::ids::ResourceId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::{Activity, BlockKey, Change, LeftWhy, Open, Outcome, SessionKey};

use super::same::record;
use crate::hooks::{AGENT_STATE_UNKNOWN, HookEvent};

/// What was so when something was last heard: a change says only what is now.
#[derive(Debug, Default)]
pub(super) struct Heard {
    blocks: BTreeMap<BlockKey, Known>,
    sessions: BTreeMap<SessionKey, String>,
    clients: BTreeMap<u32, Shown>,
}

#[derive(Debug, Clone)]
struct Known {
    alias: u32,
    session: SessionKey,
    /// The run that may still be going.
    runs: Option<wire::RunId>,
    /// The block that it is a part of.
    part_of: Option<BlockKey>,
    /// What it says that it does.
    says: Activity,
    /// The kind and the name of the agent in it, as its creator calls them.
    agent: [String; 2],
    /// What hooks heard last that it does, with all its parts.
    activity: Activity,
}

/// What a client shows. One that shows no session is only connected, as a
/// command is, and no hook hears of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Shown {
    session: Option<SessionKey>,
    block: Option<BlockKey>,
}

impl Known {
    fn of(block: &wire::Block) -> Self {
        Self {
            alias: block.alias.0,
            session: block.session,
            runs: runs(block),
            part_of: block.bound_to.filter(|_| !block.facts.placeable),
            says: Activity::Unknown,
            agent: <[String; 2]>::default(),
            activity: Activity::Unknown,
        }
    }

    const fn id(&self) -> ResourceId {
        ResourceId::local(self.alias)
    }
}

/// Its run, unless that is over.
fn runs(block: &wire::Block) -> Option<wire::RunId> {
    let run = block.run.as_ref()?;
    let over = matches!(run.state, wire::RunState::Ended | wire::RunState::Failed);
    (!over).then_some(run.id)
}

/// The code a program exited with, when one did.
const fn code(outcome: Option<&Open<Outcome>>) -> Option<i32> {
    match outcome {
        Some(Open::Known(Outcome::Exited { code })) => Some(*code),
        _ => None,
    }
}

/// What 1.x calls it.
const fn word(activity: Activity) -> &'static str {
    match activity {
        Activity::Unknown => AGENT_STATE_UNKNOWN,
        Activity::Idle => "idle",
        Activity::Working => "working",
        Activity::NeedsYou => "blocked",
        Activity::Done => "done",
    }
}

impl Heard {
    /// What is there already is no news.
    pub(super) fn new(model: &Model) -> Self {
        let blocks = model.blocks().filter_map(record::<wire::Block>);
        let sessions = model.sessions().filter_map(record::<wire::Session>);
        Self {
            blocks: blocks.map(|block| (block.key, Known::of(&block))).collect(),
            sessions: sessions.map(|one| (one.key, one.name)).collect(),
            clients: BTreeMap::new(),
        }
    }

    /// What hooks hear of this change to a session, or to the host.
    pub(super) fn hear(&mut self, session: Option<SessionKey>, change: &Change) -> Vec<HookEvent> {
        match change {
            Change::Session(session) => {
                self.sessions.insert(session.key, session.name.clone());
                Vec::new()
            }
            Change::SessionGone => session.map_or_default(|session| self.ended(session)),
            Change::Block(block) => self.block(block).into_iter().collect(),
            Change::BlockGone { block, left } => {
                let why = left.as_ref().map(|left| &left.why);
                self.gone(*block, why).into_iter().collect()
            }
            Change::Status { block, status } => self.status(*block, status).into_iter().collect(),
            Change::Client(line) => self.client(line),
            Change::ClientGone { client } => {
                let was = self.clients.remove(client).unwrap_or_default();
                self.detached(*client, was).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn name(&self, session: SessionKey) -> Option<&str> {
        self.sessions.get(&session).map(String::as_str)
    }

    fn block(&mut self, block: &wire::Block) -> Option<HookEvent> {
        let is = Known::of(block);
        let Some(had) = self.blocks.get_mut(&block.key) else {
            let event = HookEvent::after_new_pane(&is.id(), self.name(block.session));
            self.blocks.insert(block.key, is);
            return Some(event);
        };
        let ended = had.runs.is_some() && is.runs.is_none();
        had.runs = is.runs;
        had.session = is.session;
        had.part_of = is.part_of;
        let outcome = block.run.as_ref().and_then(|run| run.outcome.as_ref());
        ended.then(|| HookEvent::pane_exit(&is.id(), code(outcome)))
    }

    fn gone(&mut self, block: BlockKey, why: Option<&Open<LeftWhy>>) -> Option<HookEvent> {
        if let Some(Open::Known(LeftWhy::Moved { to })) = why {
            // It comes there as it was, and may have come already. The end of
            // the session it left is not its end.
            if let Some((block, to)) = self.blocks.get_mut(&block).zip(*to) {
                block.session = to;
            }
            return None;
        }
        let was = self.blocks.remove(&block)?;
        was.runs?;
        let outcome = match why {
            Some(Open::Known(LeftWhy::Ended { outcome })) => Some(outcome),
            _ => None,
        };
        Some(HookEvent::pane_exit(&was.id(), code(outcome)))
    }

    /// Nothing is said of the blocks it still had.
    fn ended(&mut self, session: SessionKey) -> Vec<HookEvent> {
        self.sessions.remove(&session);
        let theirs = self
            .blocks
            .extract_if(.., |_, block| block.session == session);
        let running = theirs.filter(|(_, block)| block.runs.is_some());
        running
            .map(|(_, block)| HookEvent::pane_exit(&block.id(), None))
            .collect()
    }

    /// The block that this one is a part of, or itself.
    fn whole(&self, block: BlockKey) -> BlockKey {
        let part_of = self.blocks.get(&block).and_then(|known| known.part_of);
        let part_of = part_of.filter(|whole| self.blocks.contains_key(whole));
        part_of.unwrap_or(block)
    }

    /// What a block does with all its parts. It waits when one of them does,
    /// and it knows better what it does than they do.
    fn does(&self, whole: BlockKey) -> Activity {
        let parts = self.blocks.values();
        let parts = parts.filter(|known| known.part_of == Some(whole));
        let own = self.blocks.get(&whole).into_iter();
        let mut does = own.chain(parts).map(|known| known.says);
        let first = does.next().unwrap_or(Activity::Unknown);
        does.fold(first, |does, says| match (does, says) {
            (_, Activity::NeedsYou) | (Activity::Unknown, _) => says,
            _ => does,
        })
    }

    /// A block and its parts are told of as one: each says of the same agent
    /// what it does.
    fn status(&mut self, block: BlockKey, status: &wire::Status) -> Option<HookEvent> {
        let Open::Known(says) = status.activity else {
            return None;
        };
        // Its creator's own words, which others may leave out.
        let detail = |key: &str| {
            let detail = status.detail.as_ref().and_then(|detail| detail.get(key));
            let word = detail.and_then(serde_json::Value::as_str);
            word.unwrap_or_default().to_owned()
        };
        let known = self.blocks.get_mut(&block)?;
        known.says = says;
        known.agent = ["agent_kind", "agent"].map(detail);
        let whole = self.whole(block);
        let activity = self.does(whole);
        let known = self.blocks.get_mut(&whole)?;
        let had = std::mem::replace(&mut known.activity, activity);
        if had == activity {
            return None;
        }
        let [kind, agent] = &known.agent;
        Some(HookEvent::agent_state_changed(
            &known.id(),
            kind,
            agent,
            (had != Activity::Unknown).then(|| word(had)),
            word(activity),
        ))
    }

    fn client(&mut self, line: &wire::ClientLine) -> Vec<HookEvent> {
        let id = line.client.id;
        let is = Shown {
            session: line.session,
            block: line.block.map(|at| at.block),
        };
        let was = self.clients.insert(id, is).unwrap_or_default();
        let mut events = Vec::new();
        if was.session != is.session {
            events.extend(self.detached(id, was));
            if let Some(name) = is.session.and_then(|session| self.name(session)) {
                events.push(HookEvent::client_attached(id.into(), name));
            }
        }
        if was.block != is.block
            && let Some(block) = is.block.and_then(|block| self.blocks.get(&block))
        {
            events.push(HookEvent::focus_changed(&block.id(), id.into()));
        }
        events
    }

    fn detached(&self, client: u32, was: Shown) -> Option<HookEvent> {
        let session = was.session?;
        Some(HookEvent::client_detached(
            client.into(),
            self.name(session),
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use phux_protocol::v2 as wire;
    use phux_protocol::v2::{Activity, BlockKey, Change, LeftWhy, SessionKey};

    use super::{Heard, Known};

    const BLOCK: BlockKey = BlockKey::from_bytes([7; 16]);
    const HERE: SessionKey = SessionKey::from_bytes([1; 16]);

    fn heard() -> Heard {
        let known = Known {
            alias: 7,
            session: HERE,
            runs: Some(wire::RunId(1)),
            part_of: None,
            says: Activity::Unknown,
            agent: <[String; 2]>::default(),
            activity: Activity::Unknown,
        };
        Heard {
            blocks: BTreeMap::from([(BLOCK, known)]),
            ..Heard::default()
        }
    }

    fn status(activity: Activity) -> Change {
        let status = wire::Status {
            activity: activity.into(),
            detail: Some(serde_json::json!({"agent": "claude", "agent_kind": "claude-code"})),
            ..wire::Status::default()
        };
        Change::Status {
            block: BLOCK,
            status: status.into(),
        }
    }

    #[test]
    fn what_an_agent_does_is_told_in_the_words_of_1x() {
        let mut heard = heard();
        let mut told = |activity| {
            let events = heard.hear(Some(HERE), &status(activity));
            let word = |key: &str| events.first()?.context.get(key).cloned();
            (word("from"), word("to"), word("agent-kind"))
        };
        let word = |word: &str| Some(word.to_owned());
        let kind = || word("claude-code");
        assert_eq!(told(Activity::Working), (None, word("working"), kind()));
        assert_eq!(told(Activity::Working), (None, None, None), "no news");
        let blocked = (word("working"), word("blocked"), kind());
        assert_eq!(told(Activity::NeedsYou), blocked);
        let unknown = (word("blocked"), word("unknown"), kind());
        assert_eq!(told(Activity::Unknown), unknown);
    }

    /// A pane and the session of its agent are one to a hook.
    #[test]
    fn a_question_of_a_part_is_told_once() {
        const PART: BlockKey = BlockKey::from_bytes([8; 16]);
        let mut heard = heard();
        let part = Known {
            alias: 8,
            part_of: Some(BLOCK),
            ..heard.blocks[&BLOCK].clone()
        };
        heard.blocks.insert(PART, part);
        let mut told = |block, activity| {
            let Change::Status { status, .. } = status(activity) else {
                return None;
            };
            let events = heard.hear(Some(HERE), &Change::Status { block, status });
            let event = events.first()?;
            let word = |key: &str| event.context.get(key).cloned().unwrap_or_default();
            Some((word("terminal-id"), word("to")))
        };
        let of_whole = |word: &str| Some(("7".to_owned(), word.to_owned()));
        assert_eq!(told(BLOCK, Activity::Working), of_whole("working"));
        assert_eq!(told(PART, Activity::NeedsYou), of_whole("blocked"));
        assert_eq!(told(BLOCK, Activity::NeedsYou), None);
        assert_eq!(told(PART, Activity::Unknown), None);
        assert_eq!(told(BLOCK, Activity::Working), of_whole("working"));
    }

    #[test]
    fn a_block_that_goes_elsewhere_has_not_ended() -> serde_json::Result<()> {
        let mut heard = heard();
        let made_by: wire::Kept<wire::FlavorRef> =
            serde_json::from_str(r#"{"creator":"phux.page","flavor":"page"}"#)?;
        let gone = |why: LeftWhy| Change::BlockGone {
            block: BLOCK,
            left: Some(Box::new(
                wire::Left {
                    block: BLOCK,
                    name: None,
                    made_by: made_by.clone(),
                    converses: false,
                    at: wire::Stamp(0),
                    why: why.into(),
                }
                .into(),
            )),
        };
        assert!(
            heard
                .hear(Some(HERE), &gone(LeftWhy::Moved { to: None }))
                .is_empty()
        );
        let to = Some(SessionKey::from_bytes([9; 16]));
        for change in [gone(LeftWhy::Moved { to }), Change::SessionGone] {
            assert!(heard.hear(Some(HERE), &change).is_empty());
        }
        let closed = heard.hear(Some(HERE), &gone(LeftWhy::Closed));
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].name, "pane-exit");
        Ok(())
    }

    #[test]
    fn a_session_takes_its_blocks_along() {
        let events = heard().hear(Some(HERE), &Change::SessionGone);
        assert_eq!(events.len(), 1, "{events:?}");
    }
}
