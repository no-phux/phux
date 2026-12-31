//! What a target means: one block, or a whole session.
//!
//! The words are those of [`phux_protocol::v2::words`], and the server looks
//! them up. Two things are added for people, and neither guesses:
//!
//! - `.` is `self`, as it always was.
//! - A session stands for the block in it that the last client to show it has
//!   its keyboard in, or for its only block. Otherwise its blocks are listed.

use phux_client::blocks::{Asker, BlockRow, LinkError, NotOne, only_one, row, same};
use phux_client::selector;
use phux_client_core::blocks::{Request, SessionView};
use phux_core::SessionKey;
use phux_core::block::{BlockKey, Facts};
use phux_protocol::v2 as wire;
use phux_protocol::v2::words::{Phrase, Target};
use phux_protocol::wire::frame::ErrorCode;

use super::{EXIT_FAILURE, EXIT_USAGE, LIST, Refusal, Server, codes};
use crate::commands::attach::far;
use crate::commands::json_err::CliError;

/// A session, as the host's list has it.
pub(crate) type SessionLine = wire::Kept<wire::SessionLine>;

/// Read a target, or the link to one.
pub(crate) fn read(target: &str) -> Result<Phrase, Refusal> {
    let of_link = target
        .starts_with("phux://")
        .then(|| selector::parse(target).map(|named| named.to_string()))
        .transpose()
        .map_err(|why| Refusal::new(codes::INVALID_SELECTOR, why.to_string(), LIST, EXIT_USAGE))?;
    let words = match of_link.as_deref().unwrap_or(target) {
        "." => "self",
        words => words,
    };
    Phrase::read(words, None).map_err(|why| {
        let error = CliError::new(codes::INVALID_SELECTOR, why.to_string(), LIST);
        Refusal::from_error(error.with_cause_code(why.reason()), EXIT_USAGE)
    })
}

impl Server {
    /// The one block a target means.
    pub(crate) async fn block(&mut self, target: &str) -> Result<wire::Match, Refusal> {
        let said = read(target)?;
        self.check(&said)?;
        if let Target::Named(name) = &said.target
            && let Some(session) = self.session(name.as_str()).await?
        {
            return self.main_block(&said, &session).await;
        }
        let found = self.resolve(&said).await?;
        let one = only_one(&said, &found).map_err(LinkError::NotOne)?;
        Ok(one.clone())
    }

    /// The one block a target means, for whatever writes, types or ends. Without
    /// one it is the block that this was typed in, and never a guess.
    pub(crate) async fn block_to_change(
        &mut self,
        target: Option<&str>,
    ) -> Result<wire::Match, Refusal> {
        if let Some(target) = target {
            return self.block(target).await;
        }
        self.own_block().await?.ok_or_else(|| {
            let message = "this changes a block and was typed in none, so say which you mean";
            Refusal::new(codes::AMBIGUOUS_TARGET, message, LIST, EXIT_USAGE)
        })
    }

    /// The block that has the keyboard of the client that came last.
    pub(crate) async fn block_in_front(&mut self) -> Result<Option<wire::Match>, Refusal> {
        let own = self.own_block().await?.map(|own| own.session);
        match last_shown(&self.host().await?, own) {
            Some(shown) => self.block(&format!("^{}", shown.block)).await.map(Some),
            None => Ok(None),
        }
    }

    /// The one block a target means, for what only looks. Without one it is the
    /// [one in front](Self::block_in_front), else the only block there is, else
    /// where this person was last: said here, and in JSON by the block that the
    /// answer names. In a block, all are of its own session.
    pub(crate) async fn block_to_read(
        &mut self,
        target: Option<&str>,
    ) -> Result<wire::Match, Refusal> {
        if let Some(target) = target {
            return self.block(target).await;
        }
        if let Some(front) = self.block_in_front().await? {
            return Ok(front);
        }
        let own = self.own_block().await?.map(|own| own.session);
        let host = self.host().await?;
        let filled = host
            .sessions
            .iter()
            .filter(|line| line.blocks > 0 && own.is_none_or(|own| line.session.key == own));
        let filled: Vec<_> = filled.collect();
        if filled.is_empty() {
            let message = "there is no block here";
            let remedy = "`phux new` makes a session";
            let code = codes::NO_SUCH_TARGET;
            return Err(Refusal::new(code, message, remedy, EXIT_FAILURE));
        }
        let is_one = matches!(filled[..], [only] if only.blocks == 1);
        if !is_one && let Some(left) = self.left_at(&host, own).await? {
            return Ok(left);
        }
        if let [only] = filled[..] {
            return self.block(&only.session.name).await;
        }
        let message = "no client shows a block now, so say which you mean";
        let code = codes::AMBIGUOUS_TARGET;
        Err(Refusal::new(code, message, LIST, EXIT_USAGE))
    }

    /// The same, but without a target it is first the block that this was typed in.
    pub(crate) async fn own_or_read(
        &mut self,
        target: Option<&str>,
    ) -> Result<wire::Match, Refusal> {
        match (target, self.own_block().await?) {
            (None, Some(own)) => Ok(own),
            (target, _) => self.block_to_read(target).await,
        }
    }

    /// The block that had this person's keyboard last, while it is still there.
    async fn left_at(
        &mut self,
        host: &wire::HostView,
        own: Option<wire::SessionKey>,
    ) -> Result<Option<wire::Match>, Refusal> {
        let here = |line: &&SessionLine| {
            line.host == host.host && own.is_none_or(|own| line.session.key == own)
        };
        let shown = host.sessions.iter().filter(here);
        let shown = shown.filter(|line| line.shown_at.is_some());
        let Some(last) = shown.max_by_key(|line| line.shown_at) else {
            return Ok(None);
        };
        let shown = self.link.left_at(last.session.key).await?;
        let Some(block) = shown.and_then(|shown| shown.block) else {
            return Ok(None);
        };
        let found = self.block(&format!("^{block}")).await?;
        if !self.json {
            let (at, name) = (found.alias.0, &last.session.name);
            info!("nobody is attached; this is @{at} in {name}, where you were last");
        }
        Ok(Some(found))
    }

    /// The session a target means or is in, and the block to show it at. Without
    /// a target it is the one this was typed in, else the one that the client
    /// that came last shows, else the one that they were shown last.
    pub(crate) async fn session_or_shown(
        &mut self,
        target: Option<&str>,
    ) -> Result<(wire::SessionKey, Option<wire::BlockRef>), Refusal> {
        let host = self.link.host().await?;
        let named = if let Some(target) = target {
            let Some(line) = self.session(target).await? else {
                let found = self.block(target).await?;
                return Ok((found.session, Some(found.block)));
            };
            line.session.key
        } else {
            match (self.own_block().await?, last_shown(&host, None)) {
                (Some(own), _) => own.session,
                (None, Some(shown)) => self.block(&format!("^{}", shown.block)).await?.session,
                (None, None) => {
                    let last = self.last_session().await?;
                    self.known_session(&last).await?.session.key
                }
            }
        };
        Ok((named, last_shown(&host, Some(named))))
    }

    /// `self`, when this was typed in a block that the server knows of.
    pub(crate) async fn own_block(&mut self) -> Result<Option<wire::Match>, Refusal> {
        match self.link.asker() {
            Asker::Block { .. } => self.block("self").await.map(Some),
            Asker::NoBlock { .. } | Asker::Unconfirmed => Ok(None),
        }
    }

    /// Refuse words about the caller from one who is in no block.
    pub(super) fn check(&self, said: &Phrase) -> Result<(), Refusal> {
        self.link.asker().check(said).map_err(|why| {
            let error = CliError::new(codes::CALLER_UNKNOWN, why.to_string(), LIST);
            Refusal::from_error(error.with_cause_code(why.reason()), EXIT_USAGE)
        })
    }

    /// The session with this name on this host, or with this key: `^KEY`, which
    /// is no name.
    pub(crate) async fn session(&mut self, name: &str) -> Result<Option<SessionLine>, Refusal> {
        let host = self.host().await?;
        let mut lines = host.sessions.into_iter();
        let key = name.strip_prefix('^');
        let is_meant = |session: &wire::Session| {
            key.map_or_else(
                || session.name == name,
                |key| session.key.to_string() == key,
            )
        };
        Ok(lines.find(|line| line.host == host.host && is_meant(&line.session)))
    }

    /// The session with this name, or that there is none.
    pub(crate) async fn known_session(&mut self, name: &str) -> Result<SessionLine, Refusal> {
        self.session(name).await?.ok_or_else(|| {
            let message = format!("there is no session called `{name}`");
            Refusal::new(codes::NO_SUCH_TARGET, message, LIST, EXIT_FAILURE)
        })
    }

    /// The blocks these words mean. A server that is replaced meanwhile is
    /// asked again.
    pub(super) async fn resolve(
        &mut self,
        said: &Phrase,
    ) -> Result<Vec<wire::Kept<wire::Match>>, Refusal> {
        match self.link.resolve(said).await {
            Err(why) if why.is_lost() => {
                self.again().await?;
                Ok(self.link.resolve(said).await?)
            }
            found => Ok(found?),
        }
    }

    /// The blocks these words mean, which may be none. A session or a tab of
    /// the same name is not meant.
    pub(super) async fn called(
        &mut self,
        name: &str,
    ) -> Result<Vec<wire::Kept<wire::Match>>, Refusal> {
        let said = read(name)?;
        self.check(&said)?;
        let no = match self.link.resolve(&said).await {
            Err(LinkError::Refused(no)) => no,
            Err(why) if why.is_lost() => return self.resolve(&said).await,
            found => return Ok(found?),
        };
        if no.code == ErrorCode::NotFound {
            return Ok(Vec::new());
        }
        let is_other =
            |no: &wire::Refusal| ["not_one_block", "several_match"].contains(&&*no.reason);
        let Some(meant) = no.refusal.as_ref().filter(|no| is_other(no)) else {
            return Err(LinkError::Refused(no).into());
        };
        let mut found = Vec::new();
        for block in meant.blocks.clone() {
            found.extend(self.resolve(&read(&format!("^{}", block.block))?).await?);
        }
        Ok(found)
    }

    /// Do it. Blocks have a number for a person, and the server's words of why
    /// not have their keys.
    pub(crate) async fn done(&mut self, request: &Request) -> Result<(), Refusal> {
        let Err(why) = self.link.done(request).await else {
            return Ok(());
        };
        let mut refusal = Refusal::from(why);
        for block in self.view().iter().flat_map(|view| view.blocks()) {
            let words = &mut refusal.err.message;
            let key = format!("block {}", block.key);
            *words = words.replace(&key, &format!("@{}", block.alias.0));
        }
        Err(refusal)
    }

    /// What is on this host. A server that is replaced meanwhile is asked again.
    pub(crate) async fn host(&mut self) -> Result<wire::HostView, Refusal> {
        match self.link.host().await {
            Err(why) if why.is_lost() => {
                self.again().await?;
                Ok(self.link.host().await?)
            }
            host => Ok(host?),
        }
    }

    /// Keep the records of a session, and read them.
    pub(crate) async fn watch(&mut self, session: &SessionLine) -> Result<SessionKey, Refusal> {
        let key = same(&session.session.key).map_err(LinkError::from)?;
        self.keep(key).await?;
        Ok(key)
    }

    /// Keep the records of the session with this key.
    pub(super) async fn keep(&mut self, session: SessionKey) -> Result<(), Refusal> {
        match self.link.watch(session).await {
            Err(why) if why.is_lost() => {
                self.again().await?;
                Ok(self.link.watch(session).await?)
            }
            watched => Ok(watched?),
        }
    }

    /// The block a session stands for.
    async fn main_block(
        &mut self,
        said: &Phrase,
        session: &SessionLine,
    ) -> Result<wire::Match, Refusal> {
        let host = self.host().await?;
        let typed_in = last_shown(&host, Some(session.session.key));
        self.watch(session).await?;
        let mut all = Vec::new();
        for block in self
            .link
            .mirror()
            .view()
            .into_iter()
            .flat_map(SessionView::blocks)
            // What has no view is never what a session stands for.
            .filter(|block| block.facts.placeable)
        {
            all.push(found(self.link.block(block.key)?, block)?);
        }
        let is_typed_in = |one: &&wire::Kept<wire::Match>| Some(one.block) == typed_in;
        if let Some(one) = all.iter().find(is_typed_in) {
            return Ok((**one).clone());
        }
        match only_one(said, &all) {
            Ok(one) => Ok(one.clone()),
            Err(NotOne { candidates, .. }) if candidates.is_empty() => {
                let message = format!("there is nothing in `{said}`");
                Err(Refusal::new(
                    codes::NO_SUCH_TARGET,
                    message,
                    "",
                    EXIT_FAILURE,
                ))
            }
            Err(why) => Err(LinkError::NotOne(why).into()),
        }
    }

    /// What holds for all blocks of its kind.
    pub(crate) async fn facts(&mut self, found: &wire::Match) -> Result<Facts, Refusal> {
        self.row(found).await?;
        let key: BlockKey = same(&found.block.block).map_err(LinkError::from)?;
        let view = self.link.mirror().view();
        let block = view.and_then(|view| view.block(key));
        block.map(|block| block.facts.known).ok_or_else(|| {
            Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE)
        })
    }

    /// The JSON of a block. Its session's records are read for it.
    pub(crate) async fn row(&mut self, found: &wire::Match) -> Result<BlockRow, Refusal> {
        let session = same(&found.session).map_err(LinkError::from)?;
        let key: BlockKey = same(&found.block.block).map_err(LinkError::from)?;
        self.link.watch(session).await?;
        let gone = || Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE);
        let view = self.link.mirror().view().ok_or_else(gone)?;
        view.block(key).ok_or_else(gone)?;
        Ok(row_from_here(view, key))
    }

    /// Every block a `#tag` names. Other words are the one block they mean.
    pub(crate) async fn tagged(&mut self, target: &str) -> Result<Vec<wire::Match>, Refusal> {
        let said = read(target)?;
        self.check(&said)?;
        if !matches!(said.target, Target::Tag(_)) {
            return Ok(vec![self.block(target).await?]);
        }
        let found = self.resolve(&said).await?;
        if found.is_empty() {
            let message = format!("nothing here is called `{target}`");
            return Err(Refusal::new(
                codes::NO_SUCH_TARGET,
                message,
                LIST,
                EXIT_FAILURE,
            ));
        }
        Ok(found.into_iter().map(|one| (*one).clone()).collect())
    }
}

/// The block that has the keyboard of the client that came last, of those
/// that show this session or any.
pub(super) fn last_shown(
    host: &wire::HostView,
    session: Option<wire::SessionKey>,
) -> Option<wire::BlockRef> {
    let shows = |client: &&wire::Kept<wire::ClientLine>| {
        client.block.is_some() && (session.is_none() || client.session == session)
    };
    // The greatest number is the last that came.
    let last = host.clients.iter().filter(shows);
    last.max_by_key(|client| client.client.id)?.block
}

/// The JSON of a block, with the address that means it on this computer.
pub(super) fn row_from_here(view: &SessionView, key: BlockKey) -> BlockRow {
    let mut row = row(view, key);
    row.at = row.at.map(|at| far::as_written(&at));
    row
}

fn found(
    reference: wire::BlockRef,
    block: &phux_core::block::Block,
) -> Result<wire::Kept<wire::Match>, LinkError> {
    let found = wire::Match {
        block: reference,
        alias: wire::Alias(block.alias.0),
        name: block.name.clone(),
        session: same(&block.session)?,
        made_by: same(&block.made_by)?,
    };
    Ok(found.into())
}
