//! Which block some words mean now.
//!
//! [`phux_protocol::v2::words`] reads them. This looks them up, and never
//! guesses: what fits several blocks gives them all.

use phux_core::Key16;
use phux_core::block::{Block, BlockRef, Model, NoPosition, Open, Party, Record, Side, neighbors};
use phux_protocol::v2 as wire;
use phux_protocol::v2::words::{Target, WordsError};
use phux_protocol::wire::frame::ErrorCode;

use super::answer::{No, reference};
use super::convert::{Mismatch, same};
use super::seen::{Seen, Viewer, at};

/// Who asks, and what this host is called.
#[derive(Debug, Clone, Copy)]
pub struct Asker<'a> {
    /// The block that asks, only when the server confirmed it.
    pub block: Option<BlockRef>,
    /// What it may see.
    pub viewer: &'a Viewer<'a>,
    /// This host's own name, which may stand before `@`, `^` or `%`.
    pub here: &'a str,
}

/// What words mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meant {
    /// These blocks. More than one, and nothing is guessed.
    Blocks(wire::Matches),
    /// Something on another host, which has to be asked with what is left of
    /// the words.
    Elsewhere {
        /// What that host is called here.
        host: String,
        /// The words without it.
        words: String,
    },
}

/// Answer a `RESOLVE`.
///
/// # Errors
///
/// [`No`] when the words name nothing, or something that is no block.
pub fn resolve(
    words: &str,
    of: Option<BlockRef>,
    asker: &Asker<'_>,
    model: &Model,
) -> Result<Meant, No> {
    let target: Target = words.parse().map_err(|why| unread(&why))?;
    let look = Look {
        said: words,
        target: &target,
        asker,
        seen: Seen {
            model,
            viewer: asker.viewer,
        },
    };
    if of.is_some() && !matches!(target, Target::Beside(_)) {
        return Err(unread(&WordsError::NoStart(target)));
    }
    let blocks = match &target {
        Target::Number(host, _) | Target::Key(host, _) | Target::Block(host, _)
            if host
                .as_ref()
                .is_some_and(|host| host.as_str() != asker.here) =>
        {
            return Ok(elsewhere(&target));
        }
        Target::Asker => vec![look.asker()?],
        Target::Starter => vec![look.starter()?],
        Target::Beside(side) => look.beside(here(*side), of)?,
        Target::Number(_, number) => look.blocks(|block| block.alias.0 == number.0),
        Target::Key(_, start) => look.by_key(start.as_str())?,
        Target::Block(_, name) => look.named(name.as_str()),
        Target::Named(name) => look.session_or_block(name.as_str())?,
        Target::Tab(session, tab) => return Err(look.tab(session.as_str(), tab.as_str())),
        Target::Tag(_) => {
            let message = format!("`{words}`: this phux keeps no tags");
            return Err(No::new(ErrorCode::NotFound, "not_found", message));
        }
    };
    if blocks.is_empty() {
        return Err(look.nothing());
    }
    let matches = blocks.into_iter().map(|block| found(block, model));
    let blocks = matches.collect::<Result<_, _>>();
    let blocks = blocks
        .map_err(|why: Mismatch| No::new(ErrorCode::InternalError, "internal", why.to_string()))?;
    Ok(Meant::Blocks(wire::Matches {
        blocks,
        extra: wire::Extra::new(),
    }))
}

fn unread(why: &WordsError) -> No {
    No::new(ErrorCode::InvalidCommand, why.reason(), why.to_string())
}

const fn here(side: wire::Side) -> Side {
    match side {
        wire::Side::Left => Side::Left,
        wire::Side::Right => Side::Right,
        wire::Side::Above => Side::Above,
        wire::Side::Below => Side::Below,
    }
}

fn elsewhere(target: &Target) -> Meant {
    let (host, rest) = match target.clone() {
        Target::Number(host, number) => (host, Target::Number(None, number)),
        Target::Key(host, start) => (host, Target::Key(None, start)),
        Target::Block(host, name) => (host, Target::Block(None, name)),
        other => (None, other),
    };
    Meant::Elsewhere {
        host: host.map_or_default(|host| host.to_string()),
        words: rest.to_string(),
    }
}

fn found(block: &Block, model: &Model) -> Result<wire::Kept<wire::Match>, Mismatch> {
    Ok(wire::Match {
        block: reference(block, model),
        alias: wire::Alias(block.alias.0),
        name: block.name.clone(),
        session: super::convert::session(block.session),
        made_by: same(&block.made_by)?,
    }
    .into())
}

struct Look<'a> {
    said: &'a str,
    target: &'a Target,
    asker: &'a Asker<'a>,
    seen: Seen<'a>,
}

impl<'a> Look<'a> {
    fn no(&self, reason: &str, message: &str) -> No {
        let message = format!("`{}`: {message}", self.said);
        No::new(ErrorCode::NotFound, reason, message)
    }

    fn nothing(&self) -> No {
        let hint = self.target.hint().map(|hint| format!("; {hint}"));
        let message = format!("nothing here is called that{}", hint.unwrap_or_default());
        self.no("not_found", &message)
    }

    /// A block by its reference, if the viewer may know of it. The one that
    /// asks knows of itself.
    fn find(&self, wanted: BlockRef) -> Option<&'a Block> {
        if self.asker.block == Some(wanted) {
            return at(self.seen.model, wanted);
        }
        self.seen.by_reference(wanted)
    }

    fn asker(&self) -> Result<&'a Block, No> {
        let Some(asker) = self.asker.block else {
            let message = "phux can't tell which block you are; name one, such as `@7`";
            let mut no = self.no("caller_unconfirmed", message);
            no.code = ErrorCode::PermissionDenied;
            return Err(no);
        };
        let gone = || self.no("not_found", "your own block is not on this host");
        self.find(asker).ok_or_else(gone)
    }

    fn starter(&self) -> Result<&'a Block, No> {
        let asker = self.asker()?;
        let Open::Known(Party::Block(starter)) = &asker.started_by.party else {
            return Err(self.no("not_found", "no block opened yours"));
        };
        let gone = || self.no("not_found", "the block that opened yours is not here");
        self.find(*starter).ok_or_else(gone)
    }

    /// Every block that touches one side of where a block is, in the tab as
    /// this viewer sees it.
    fn beside(&self, side: Side, of: Option<BlockRef>) -> Result<Vec<&'a Block>, No> {
        let from = match of {
            None => self.asker()?,
            Some(of) => {
                let gone = || self.no("not_found", "there is no such block to start from");
                self.find(of).ok_or_else(gone)?
            }
        };
        let model = self.seen.model;
        // What it stands by may be hidden from this viewer; its own block
        // then has no place it could know of.
        let place = model
            .position(from.key)
            .filter(|(_, stands_for)| *stands_for == from.key || self.seen.knows(*stands_for));
        let Some((tab, stands_for)) = place else {
            let message = format!(
                "{}; say which block to start from",
                NoPosition::NoPlace(from.key)
            );
            let reason = if of.is_none() {
                "self_has_no_place"
            } else {
                "no_place"
            };
            return Err(self.no(reason, &message));
        };
        let sees = |key| key == stands_for || self.seen.knows(key);
        let drawn = model.drawn(tab).and_then(|drawn| drawn.retain(sees));
        let around = drawn
            .as_ref()
            .and_then(|drawn| neighbors(drawn, stands_for, side));
        let Some(around) = around else {
            return Err(self.no("closing", &NoPosition::Closing(stands_for).to_string()));
        };
        let blocks = around.into_iter().flat_map(phux_core::block::Stack::blocks);
        let blocks: Vec<_> = blocks.filter_map(|key| model.block(*key)).collect();
        if blocks.is_empty() {
            return Err(self.no("nothing_there", "there is nothing on that side"));
        }
        Ok(blocks)
    }

    fn blocks(&self, fits: impl Fn(&Block) -> bool) -> Vec<&'a Block> {
        let all = self.seen.model.blocks();
        let seen = all.filter(|block| self.seen.viewer.sees_row(block));
        seen.filter(|block| fits(block)).collect()
    }

    fn named(&self, name: &str) -> Vec<&'a Block> {
        self.blocks(|block| block.name.as_deref() == Some(name))
    }

    fn sessions(&self, fits: impl Fn(&phux_core::block::Session) -> bool) -> usize {
        let all = self.seen.model.sessions();
        let seen = all.filter(|session| self.seen.viewer.sees_session(session.key));
        seen.filter(|session| fits(session)).count()
    }

    fn by_key(&self, start: &str) -> Result<Vec<&'a Block>, No> {
        let model = self.seen.model;
        let blocks = self.blocks(|block| block.key.matches_prefix(start));
        let sessions = self.sessions(|session| session.key.matches_prefix(start));
        let tabs = model.tabs().filter(|tab| tab.key.matches_prefix(start));
        let tabs = tabs.filter(|tab| !self.seen.hides(&Record::Tab(tab.key)));
        self.only_blocks(blocks, sessions, tabs.count())
    }

    fn session_or_block(&self, name: &str) -> Result<Vec<&'a Block>, No> {
        let sessions = self.sessions(|session| session.name == name);
        self.only_blocks(self.named(name), sessions, 0)
    }

    /// The answer can only hold blocks, so say what else there was.
    fn only_blocks(
        &self,
        blocks: Vec<&'a Block>,
        sessions: usize,
        tabs: usize,
    ) -> Result<Vec<&'a Block>, No> {
        let (reason, message) = match (blocks.len(), sessions + tabs) {
            (_, 0) => return Ok(blocks),
            (0, 1) if tabs == 0 => ("not_one_block", "that is a session, and not a block"),
            (0, 1) => ("not_one_block", "that is a tab, and not a block"),
            _ => (
                "several_match",
                "several things are called that, and not all are blocks",
            ),
        };
        let mut no = self.no(reason, message);
        no.code = ErrorCode::InvalidCommand;
        let model = self.seen.model;
        let blocks = blocks.into_iter().take(wire::MAX_LIST);
        no.refusal.blocks = blocks.map(|block| reference(block, model)).collect();
        Err(no)
    }

    /// A tab is never a block, so this only tells whether there is one.
    fn tab(&self, session: &str, tab: &str) -> No {
        let model = self.seen.model;
        let sees = |key| self.seen.viewer.sees_session(key);
        let sessions = model.sessions();
        let mut sessions = sessions.filter(|row| row.name == session && sees(row.key));
        let is = |key: &_| {
            let row = model.tab(*key);
            let named = row.is_some_and(|row| row.name.as_deref() == Some(tab));
            named && !self.seen.hides(&Record::Tab(*key))
        };
        if !sessions.any(|session| session.tabs.iter().any(is)) {
            return self.nothing();
        }
        let mut no = self.no("not_one_block", "that is a tab, and not a block");
        no.code = ErrorCode::InvalidCommand;
        no
    }
}
