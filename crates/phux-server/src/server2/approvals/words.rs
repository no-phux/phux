//! What a request would do, in words for the person who decides.
//!
//! Names are quoted: whoever asks may have chosen them.

use phux_core::block::{Block, BlockKey, CloseTarget, Op, TabKey};
use phux_core::{SessionKey, escape_command};
use phux_protocol::text::{plain_message, quoted};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{BlockCall, Target};
use phux_resource::creator::StartSummary;

use super::Reach;
use crate::edge2::Asked;
use crate::server2::host::Server;

/// So many are named, and more are counted.
const NAMED: usize = 3;

/// What it reaches, as a grant would name it.
pub(super) fn subjects(reach: &Reach) -> Vec<String> {
    let sessions = reach.sessions.iter().map(|key| format!("session:{key}"));
    let blocks = reach
        .blocks
        .iter()
        .map(|(key, _)| format!("resource:{key}"));
    let all: Vec<_> = sessions.chain(blocks).collect();
    if all.is_empty() {
        return vec!["global".to_owned()];
    }
    all
}

/// A call of a method.
pub(super) fn calls(ask: &BlockCall) -> String {
    match &*ask.to {
        Target::Host => format!("Use {} of this computer", quoted(&ask.method)),
        Target::Creator(name) => {
            format!("Use {} of {}", quoted(&ask.method), quoted(name.as_str()))
        }
        Target::Block(_) => format!("Use {} on", quoted(&ask.method)),
    }
}

/// What an opaque value says. One that is no text is only measured.
pub(super) fn text_of(value: &wire::Opaque) -> String {
    let (bytes, format) = (&value.bytes, quoted(value.format.as_str()));
    std::str::from_utf8(bytes).map_or_else(
        |_| format!("{} bytes of {format}", bytes.len()),
        plain_message,
    )
}

/// Something of this protocol, as it is written.
pub(super) fn json_of(sent: &impl serde::Serialize) -> String {
    serde_json::to_string(sent).map_or_else(|why| why.to_string(), |text| plain_message(&text))
}

/// All that a change says beside what it does to what: the request itself, and
/// the options that came with it, such as a program to run.
pub(super) fn sent_with(asked: &Asked) -> String {
    let options = asked.options.iter().map(text_of);
    let all: Vec<_> = options.chain([json_of(&asked.command.op)]).collect();
    all.join("\n")
}

/// What a start runs, a line for each thing.
pub(super) fn runs(said: &StartSummary) -> String {
    let one = |text: &str| escape_command(&[text.to_owned()]);
    let argv = Some(escape_command(&said.argv)).filter(|argv| !argv.is_empty());
    let folder = said.directory.as_ref();
    let folder = folder.map(|folder| format!("in {}", one(&folder.to_string_lossy())));
    let names = Some(escape_command(&said.env_names)).filter(|names| !names.is_empty());
    let names = names.map(|names| format!("with {names} in its environment"));
    let note = said.whole.as_ref().or(said.note.as_ref());
    let note = note.map(|note| one(note));
    let all: Vec<_> = [argv, folder, names, note].into_iter().flatten().collect();
    all.join("\n")
}

impl Server {
    fn session_called(&self, key: SessionKey) -> String {
        let name = self.known.session(key).map(|session| &session.name);
        name.map_or_else(
            || "a session".to_owned(),
            |name| format!("session {}", quoted(name)),
        )
    }

    fn tab_called(&self, key: TabKey) -> String {
        let Some(tab) = self.known.tab(key) else {
            return "a tab".to_owned();
        };
        let session = self.session_called(tab.session);
        let name = tab.name.as_ref();
        name.map_or_else(
            || format!("a tab of {session}"),
            |name| format!("tab {} of {session}", quoted(name)),
        )
    }

    pub(super) fn block_called(&self, key: BlockKey) -> String {
        let Some(block) = self.known.block(key) else {
            return "what is gone".to_owned();
        };
        let (at, session) = (block.alias.0, self.session_called(block.session));
        self.title_of(block).map_or_else(
            || format!("@{at} in {session}"),
            |title| format!("{} (@{at}) in {session}", quoted(title)),
        )
    }

    fn title_of(&self, block: &Block) -> Option<String> {
        let own = block.name.clone();
        own.or_else(|| self.registry.status(block.key).title)
    }

    fn blocks_called(&self, blocks: &[BlockKey]) -> String {
        if blocks.len() > NAMED {
            return format!("{} blocks", blocks.len());
        }
        let blocks: Vec<_> = blocks.iter().map(|key| self.block_called(*key)).collect();
        blocks.join(", ")
    }

    /// `does` to all that it reaches.
    pub(super) fn with_things(&self, does: &str, reach: &Reach) -> String {
        let sessions = reach.sessions.iter().map(|key| self.session_called(*key));
        let blocks: Vec<_> = reach.blocks.iter().map(|(key, _)| *key).collect();
        let blocks = Some(self.blocks_called(&blocks)).filter(|blocks| !blocks.is_empty());
        let things: Vec<_> = sessions.chain(blocks).collect();
        format!("{does} {}", things.join(", "))
            .trim_end()
            .to_owned()
    }

    /// What a close takes with it.
    fn closes(&self, target: CloseTarget, reach: &Reach) -> String {
        let what = match target {
            CloseTarget::Session(key) => self.session_called(key),
            CloseTarget::Tab(key) => self.tab_called(key),
            CloseTarget::Block(key) => self.block_called(key),
        };
        let is_it = |key| target == CloseTarget::Block(key);
        let others = reach.blocks.iter().map(|(key, _)| *key);
        let others: Vec<_> = others.filter(|key| !is_it(*key)).collect();
        if others.is_empty() {
            return what;
        }
        format!("{what} with {}", self.blocks_called(&others))
    }

    /// A change of the records.
    pub(super) fn says_change(&self, op: &Op, reach: &Reach) -> String {
        let to = |name: &Option<String>| {
            let name = name.as_ref();
            name.map_or_else(
                || "to nothing".to_owned(),
                |name| format!("to {}", quoted(name)),
            )
        };
        match op {
            Op::SessionCreate { name, .. } | Op::SessionEnsure { name, .. } => {
                format!("Make session {}", quoted(name))
            }
            Op::SessionRename { session, name } => {
                let what = self.session_called(*session);
                format!("Rename {what} to {}", quoted(name))
            }
            Op::TabOpen { session, .. } => {
                format!("Open a tab in {}", self.session_called(*session))
            }
            Op::TabRename { tab, name } => format!("Rename {} {}", self.tab_called(*tab), to(name)),
            Op::TabMove { tab, to, .. } => {
                let to = self.session_called(*to);
                format!("Move {} to {to}", self.tab_called(*tab))
            }
            Op::Open { .. } => "Open something new".to_owned(),
            Op::Place { block, .. } => format!("Move {}", self.block_called(*block)),
            Op::BlockRename { block, name, .. } => {
                format!("Rename {} {}", self.block_called(*block), to(name))
            }
            Op::Close { target, .. } => format!("Close {}", self.closes(*target, reach)),
            Op::UndoClose { .. } => {
                let closes = self.known.closes();
                let undone = closes.filter(|close| reach.undone.contains(&close.close));
                let undone: Vec<_> = undone
                    .map(|close| self.closes(close.target, reach))
                    .collect();
                format!("Undo the close of {}", undone.join(", "))
            }
            Op::StopRun { block, .. } => format!("Stop {}", self.block_called(*block)),
            Op::RunAgain { block, .. } => format!("Run {} again", self.block_called(*block)),
            _ => self.with_things("Change", reach),
        }
    }
}
