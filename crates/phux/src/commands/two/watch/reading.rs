//! What a server has, before the first change is told and after a gap.
//!
//! First it listens, then it reads. The server answers in the order in which
//! things happen, so what comes before an answer is in it.

use std::collections::{BTreeMap, BTreeSet};

use phux_client::blocks::{Link, LinkError};
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::{EventSent, Failed, HostViewed, SessionViewed, ToClient};
use phux_protocol::v2::{self as wire, Change, SessionKey};
use phux_protocol::wire::frame::ErrorCode;

use super::lines::{Known, Line};

pub(super) struct Reading {
    /// Read this session alone.
    only: Option<wire::SessionOn>,
    pub(super) known: Known,
    listed: BTreeSet<SessionKey>,
    is_listed: bool,
    /// Those that are being read, with the request and what came of it.
    waits: BTreeMap<SessionKey, (u32, Option<wire::SessionView>)>,
    has_begun: bool,
}

impl Reading {
    pub(super) async fn start(
        link: &mut Link,
        block: Option<&wire::Match>,
    ) -> Result<Self, LinkError> {
        let mut reading = Self {
            only: block.map(|found| wire::SessionOn {
                host: found.block.host,
                session: found.session,
            }),
            known: Known::new(block.map(|found| found.block.block)),
            listed: BTreeSet::new(),
            is_listed: false,
            waits: BTreeMap::new(),
            has_begun: false,
        };
        reading.listen(link).await?;
        Ok(reading)
    }

    /// Also on the link to another server. What happened in between is then
    /// told once.
    pub(super) async fn listen(&mut self, link: &mut Link) -> Result<(), LinkError> {
        let to = wire::Subscription {
            every_session: self.only.is_none(),
            sessions: self.only.iter().cloned().collect(),
            ..wire::Subscription::default()
        };
        let subscribe = ask::Subscribe {
            request_id: link.number(),
            caller: None,
            to: Box::new(to),
            asked_by: None,
        };
        link.send(subscribe).await?;
        self.all(link).await
    }

    async fn all(&mut self, link: &mut Link) -> Result<(), LinkError> {
        self.listed.clear();
        self.waits.clear();
        self.is_listed = self.only.is_some();
        if let Some(only) = &self.only {
            return self.session(link, only.session).await;
        }
        let read = ask::HostRead {
            request_id: link.number(),
            caller: None,
            asked_by: None,
        };
        link.send(read).await
    }

    async fn session(&mut self, link: &mut Link, session: SessionKey) -> Result<(), LinkError> {
        let request_id = link.number();
        self.waits.insert(session, (request_id, None));
        let read = ask::SessionRead {
            request_id,
            caller: None,
            session,
            host: None,
            name: None,
            asked_by: None,
        };
        link.send(read).await
    }

    /// What there is to tell of a message.
    pub(super) async fn hear(
        &mut self,
        link: &mut Link,
        message: ToClient,
    ) -> Result<Vec<Line>, LinkError> {
        let lines = match message {
            ToClient::Failed(failed) => match self.is_gone(&failed) {
                Some(session) => {
                    self.waits.remove(&session);
                    self.known.session_gone(session)
                }
                None => return Err(LinkError::Refused(failed.into())),
            },
            ToClient::HostViewed(part) if !self.is_listed => self.host(link, &part).await?,
            ToClient::SessionViewed(part) => self.viewed(&part)?,
            ToClient::EventSent(event) if self.is_ahead_of(&event) => Vec::new(),
            ToClient::EventSent(event) if is_missed(&event) => {
                self.all(link).await?;
                Vec::new()
            }
            ToClient::EventSent(event) => {
                let lines = self.known.hear(&event);
                if let Some(session) = self.known.moved_to(&event)
                    && let Some(only) = &mut self.only
                {
                    only.session = session;
                    self.listen(link).await?;
                }
                lines
            }
            _ => Vec::new(),
        };
        let had_begun = self.has_begun;
        self.has_begun |= self.is_listed && self.waits.is_empty();
        Ok(if had_begun { lines } else { Vec::new() })
    }

    /// The session that was to be read, and is not there any more.
    fn is_gone(&self, failed: &Failed) -> Option<SessionKey> {
        let mut waits = self.waits.iter();
        let read = waits.find(|(_, (request, _))| failed.request_id == Some(*request));
        let (session, _) = read.filter(|_| failed.code == ErrorCode::NotFound)?;
        Some(*session)
    }

    fn is_ahead_of(&self, event: &EventSent) -> bool {
        let waits = |session| self.waits.contains_key(&session);
        !self.is_listed || event.session.is_some_and(waits)
    }

    async fn host(&mut self, link: &mut Link, part: &HostViewed) -> Result<Vec<Line>, LinkError> {
        let host = &part.view;
        let here = host.sessions.iter().filter(|line| line.host == host.host);
        for session in here.map(|line| line.session.key) {
            self.listed.insert(session);
            self.session(link, session).await?;
        }
        if part.more == Some(true) {
            return Ok(Vec::new());
        }
        self.is_listed = true;
        Ok(self.known.keep(&self.listed))
    }

    /// A part of a session. The blocks of one can come in several.
    fn viewed(&mut self, part: &SessionViewed) -> Result<Vec<Line>, LinkError> {
        let view = part.view.read();
        let view = view.map_err(|why| LinkError::Nonsense(why.to_string()))?;
        let key = view.session.key;
        let Some((_, whole)) = self.waits.get_mut(&key) else {
            return Ok(Vec::new());
        };
        match whole {
            None => *whole = Some(view),
            Some(whole) => whole.blocks.extend(view.blocks),
        }
        if part.more == Some(true) {
            return Ok(Vec::new());
        }
        let whole = self.waits.remove(&key).and_then(|(_, whole)| whole);
        Ok(whole.map_or_default(|whole| self.known.read(&whole)))
    }
}

fn is_missed(event: &EventSent) -> bool {
    !matches!(event.event.change.known(), Some(change) if !matches!(change, Change::Missed))
}
