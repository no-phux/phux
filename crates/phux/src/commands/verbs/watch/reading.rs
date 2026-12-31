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
use super::views::Views;

pub(super) struct Reading {
    /// Read this session alone.
    only: Option<wire::SessionOn>,
    pub(super) known: Known,
    /// Tell what clients show, and nothing else.
    views: Option<Views>,
    listed: BTreeSet<SessionKey>,
    is_listed: bool,
    /// Those that are being read, with the request and what came of it.
    waits: BTreeMap<SessionKey, (u32, Option<wire::SessionView>)>,
    /// The request that looks for the one block, when its session lacks it.
    seeks: Option<u32>,
    /// All of it is read, and what is gone is told.
    is_read: bool,
    /// It was so once. Only then is there news.
    has_begun: bool,
}

impl Reading {
    pub(super) async fn start(
        link: &mut Link,
        block: Option<&wire::Match>,
        clients: bool,
    ) -> Result<Self, LinkError> {
        let mut reading = Self {
            only: block.map(|found| wire::SessionOn {
                host: found.block.host,
                session: found.session,
            }),
            known: Known::new(block),
            views: clients.then(Views::default),
            listed: BTreeSet::new(),
            is_listed: false,
            waits: BTreeMap::new(),
            seeks: None,
            is_read: false,
            has_begun: false,
        };
        reading.listen(link).await?;
        Ok(reading)
    }

    /// Also on the link to another server. What happened in between is then
    /// told once.
    pub(super) async fn listen(&mut self, link: &mut Link) -> Result<(), LinkError> {
        let to = wire::Subscription {
            host: self.views.is_some(),
            every_session: self.only.is_none(),
            sessions: self.only.iter().copied().collect(),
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
        self.seeks = None;
        self.is_read = false;
        self.known.begin();
        if let Some(views) = &mut self.views {
            views.begin();
        }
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
        let mut lines = match message {
            ToClient::Failed(failed) if self.is_nowhere(&failed) => {
                return self.sought(link, None).await;
            }
            ToClient::Failed(failed) => match self.is_gone(&failed) {
                Some(session) => {
                    self.waits.remove(&session);
                    self.known.unlisted(session).into_iter().collect()
                }
                None => return Err(LinkError::Refused(failed.into())),
            },
            ToClient::Resolved(part) if self.seeks == Some(part.request_id) => {
                return self.sought(link, part.matches.blocks.first()).await;
            }
            ToClient::HostViewed(part) if !self.is_listed => self.host(link, &part).await?,
            ToClient::SessionViewed(part) => match self.whole(&part)? {
                Some(whole) => {
                    let lines = self.known.read(&whole);
                    self.news(lines)
                }
                None => Vec::new(),
            },
            ToClient::EventSent(event) if self.is_ahead_of(&event) => Vec::new(),
            ToClient::EventSent(event) if is_missed(&event) => {
                self.all(link).await?;
                Vec::new()
            }
            ToClient::EventSent(event) => {
                if let Some(views) = &mut self.views {
                    views.hear(event.event.change.known());
                }
                let lines = self.known.hear(&event);
                if let Some(session) = self.known.moved_to(&event) {
                    self.goes_on_in(link, session).await?;
                }
                lines
            }
            _ => Vec::new(),
        };
        let is_over = self.is_listed && self.waits.is_empty();
        if is_over && !self.is_read && self.seeks.is_none() {
            lines.extend(self.judge(link).await?);
        }
        if let Some(views) = &mut self.views {
            // Before all is read, not every pane has its number here.
            lines = if self.is_read {
                views.news(&self.known)
            } else {
                Vec::new()
            };
        }
        Ok(lines)
    }

    /// Everything is read, so what nobody has is gone. The one block is first
    /// looked for elsewhere: it may have moved while nobody listened, and a
    /// server that was replaced since does not know from where.
    async fn judge(&mut self, link: &mut Link) -> Result<Vec<Line>, LinkError> {
        let Some(lost) = self.known.lost() else {
            return Ok(self.over());
        };
        let request_id = link.number();
        self.seeks = Some(request_id);
        let resolve = ask::Resolve {
            request_id,
            caller: None,
            words: format!("^{lost}"),
            of: None,
            asked_by: None,
        };
        link.send(resolve).await?;
        Ok(Vec::new())
    }

    async fn sought(
        &mut self,
        link: &mut Link,
        found: Option<&wire::Kept<wire::Match>>,
    ) -> Result<Vec<Line>, LinkError> {
        self.seeks = None;
        let Some(found) = found else {
            return Ok(self.over());
        };
        self.goes_on_in(link, found.session).await?;
        Ok(Vec::new())
    }

    fn over(&mut self) -> Vec<Line> {
        let gone = self.known.gone();
        let lines = self.news(gone);
        self.is_read = true;
        self.has_begun = true;
        lines
    }

    /// All that the first reading has was so before, but for a block that
    /// closed after it was found.
    fn news(&self, mut lines: Vec<Line>) -> Vec<Line> {
        lines.retain(|line| self.has_begun || line.word == "pane_closed");
        lines
    }

    /// Follow the one block into another session.
    async fn goes_on_in(&mut self, link: &mut Link, to: SessionKey) -> Result<(), LinkError> {
        if let Some(only) = &mut self.only {
            only.session = to;
        }
        self.listen(link).await
    }

    /// Whether the server knows nothing of the block that is looked for.
    fn is_nowhere(&self, failed: &Failed) -> bool {
        let is_it = self.seeks.is_some() && failed.request_id == self.seeks;
        is_it && failed.code == ErrorCode::NotFound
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
        if let Some(views) = &mut self.views {
            views.read(&host.clients);
        }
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
    fn whole(&mut self, part: &SessionViewed) -> Result<Option<wire::SessionView>, LinkError> {
        let view = part.view.read();
        let view = view.map_err(|why| LinkError::Nonsense(why.to_string()))?;
        let key = view.session.key;
        let Some((_, whole)) = self.waits.get_mut(&key) else {
            return Ok(None);
        };
        match whole {
            None => *whole = Some(view),
            Some(whole) => whole.blocks.extend(view.blocks),
        }
        if part.more == Some(true) {
            return Ok(None);
        }
        Ok(self.waits.remove(&key).and_then(|(_, whole)| whole))
    }
}

fn is_missed(event: &EventSent) -> bool {
    !matches!(event.event.change.known(), Some(change) if !matches!(change, Change::Missed))
}
