//! What a target means: one block, or a whole session.
//!
//! The words are those of [`phux_protocol::v2::words`], and the server looks
//! them up. Two things are added for people, and neither guesses:
//!
//! - `.` is `self`, as it always was.
//! - A session stands for the block in it that the last client to show it has
//!   its keyboard in, or for its only block. Otherwise its blocks are listed.

use phux_client::blocks::{Asker, LinkError, NotOne, only_one, row, same};
use phux_client_core::blocks::SessionView;
use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::words::{Phrase, Target};

use super::{EXIT_FAILURE, EXIT_USAGE, LIST, Refusal, Two, codes};
use crate::commands::json_err::CliError;

/// A session, as the host's list has it.
pub(crate) type SessionLine = wire::Kept<wire::SessionLine>;

/// Read a target.
pub(crate) fn read(target: &str) -> Result<Phrase, Refusal> {
    let words = if target == "." { "self" } else { target };
    Phrase::read(words, None).map_err(|why| {
        let error = CliError::new(codes::INVALID_SELECTOR, why.to_string(), LIST);
        Refusal::from_error(error.with_cause_code(why.reason()), EXIT_USAGE)
    })
}

impl Two {
    /// The one block a target means.
    pub(crate) async fn block(&mut self, target: &str) -> Result<wire::Match, Refusal> {
        let said = read(target)?;
        self.check(&said)?;
        if let Target::Named(name) = &said.target
            && let Some(session) = self.session(name.as_str()).await?
        {
            return self.main_block(&said, &session).await;
        }
        let found = self.link.resolve(&said).await?;
        let one = only_one(&said, &found).map_err(LinkError::NotOne)?;
        Ok(one.clone())
    }

    /// `self`, when this was typed in a block that the server knows of.
    pub(crate) async fn own_block(&mut self) -> Result<Option<wire::Match>, Refusal> {
        match self.link.asker() {
            Asker::Block { .. } => self.block("self").await.map(Some),
            Asker::NoBlock { .. } | Asker::Unconfirmed => Ok(None),
        }
    }

    /// Refuse words about the caller from one who is in no block.
    fn check(&self, said: &Phrase) -> Result<(), Refusal> {
        self.link.asker().check(said).map_err(|why| {
            let error = CliError::new(codes::CALLER_UNKNOWN, why.to_string(), LIST);
            Refusal::from_error(error.with_cause_code(why.reason()), EXIT_USAGE)
        })
    }

    /// The session with this name on this host.
    pub(crate) async fn session(&mut self, name: &str) -> Result<Option<SessionLine>, Refusal> {
        let host = self.link.host().await?;
        let mut lines = host.sessions.into_iter();
        Ok(lines.find(|line| line.host == host.host && line.session.name == name))
    }

    /// The session with this name, or that there is none.
    pub(crate) async fn known_session(&mut self, name: &str) -> Result<SessionLine, Refusal> {
        self.session(name).await?.ok_or_else(|| {
            let message = format!("there is no session called `{name}`");
            Refusal::new(codes::NO_SUCH_TARGET, message, LIST, EXIT_FAILURE)
        })
    }

    /// Keep the records of a session, and read them.
    pub(crate) async fn watch(&mut self, session: &SessionLine) -> Result<SessionKey, Refusal> {
        let key = same(&session.session.key).map_err(LinkError::from)?;
        self.link.watch(key).await?;
        Ok(key)
    }

    /// The block a session stands for.
    async fn main_block(
        &mut self,
        said: &Phrase,
        session: &SessionLine,
    ) -> Result<wire::Match, Refusal> {
        let host = self.link.host().await?;
        let shows = |client: &&wire::Kept<wire::ClientLine>| {
            client.session == Some(session.session.key) && client.block.is_some()
        };
        // The greatest number is the last that came.
        let clients = host.clients.iter().filter(shows);
        let last = clients.max_by_key(|client| client.client.id);
        let typed_in = last.and_then(|client| client.block);
        self.watch(session).await?;
        let mut all = Vec::new();
        for block in self
            .link
            .mirror()
            .view()
            .into_iter()
            .flat_map(SessionView::blocks)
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

    /// The JSON of a block. Its session's records are read for it.
    pub(crate) async fn row(
        &mut self,
        found: &wire::Match,
    ) -> Result<phux_client::blocks::BlockRow, Refusal> {
        let session = same(&found.session).map_err(LinkError::from)?;
        let key: BlockKey = same(&found.block.block).map_err(LinkError::from)?;
        self.link.watch(session).await?;
        let gone = || Refusal::new(codes::NO_SUCH_TARGET, "it has just gone", "", EXIT_FAILURE);
        let view = self.link.mirror().view().ok_or_else(gone)?;
        view.block(key).ok_or_else(gone)?;
        Ok(row(view, key))
    }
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
