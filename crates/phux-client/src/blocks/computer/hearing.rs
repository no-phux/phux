//! What a server says, put into the [`Records`].

use std::collections::BTreeMap;

use phux_client_core::blocks::{At, Change, Heard, HostChange, HostUpdate, Mirror, Update};
use phux_client_runtime::connection::phase;
use phux_core::{InstanceId, SessionKey};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::{EventSent, HelloOk, HostViewed, SessionViewed, ToClient};

use super::Records;
use super::inner::Shown;
use crate::blocks::link::LinkError;
use crate::blocks::same::{changes, host_change, host_read, read, same};

/// Gives out the numbers of requests.
pub(super) type Number<'a> = &'a dyn Fn() -> u32;

/// What was read on one connection, and is still to be.
#[derive(Debug)]
pub(super) struct Hearing {
    server: InstanceId,
    host: wire::HostKey,
    /// What was asked for, and the parts that came.
    reads: BTreeMap<u32, Reading>,
    /// The sessions that the server tells of.
    follows: Vec<(SessionKey, wire::SessionOn)>,
    /// Changes of a commit that is not all here.
    of_host: Vec<HostChange>,
    of_sessions: BTreeMap<SessionKey, Vec<Change>>,
}

#[derive(Debug)]
enum Reading {
    /// It only listens from then on.
    Listens,
    Host(Option<Box<wire::HostView>>),
    Session(SessionKey, Option<Box<wire::SessionView>>),
}

/// What came of a message.
#[derive(Debug)]
pub(super) enum Took {
    /// Nothing that anybody has to know.
    Nothing,
    /// It is about the records. This is to be asked for then.
    Records(Vec<FromClient>),
    /// It is not.
    Not(Box<ToClient>),
}

impl Took {
    fn not(message: impl Into<ToClient>) -> Self {
        Self::Not(Box::new(message.into()))
    }
}

impl Hearing {
    pub(super) fn new(hello: &HelloOk) -> Result<Self, LinkError> {
        Ok(Self {
            server: same(&hello.server)?,
            host: hello.host,
            reads: BTreeMap::new(),
            follows: Vec::new(),
            of_host: Vec::new(),
            of_sessions: BTreeMap::new(),
        })
    }

    /// Ask for the host's lists. First listen, then read: nothing falls in
    /// between.
    pub(super) fn begin(&mut self, records: &mut Records, number: Number<'_>) -> Vec<FromClient> {
        // What is here may still be drawn.
        let _ = records.host.missed();
        vec![self.subscribe(number()), self.read_host(number())]
    }

    fn read_host(&mut self, number: u32) -> FromClient {
        self.reads.insert(number, Reading::Host(None));
        let read = ask::HostRead {
            request_id: number,
            caller: None,
            asked_by: None,
        };
        read.into()
    }

    fn subscribe(&mut self, number: u32) -> FromClient {
        self.reads.insert(number, Reading::Listens);
        let subscribe = ask::Subscribe {
            request_id: number,
            caller: None,
            to: Box::new(wire::Subscription {
                host: true,
                sessions: self.follows.iter().map(|(_, on)| *on).collect(),
                ..wire::Subscription::default()
            }),
            asked_by: None,
        };
        subscribe.into()
    }

    /// Follow the sessions that are shown and those that need somebody, and no
    /// other. Returns what is to be asked for.
    pub(super) fn follow(
        &mut self,
        records: &mut Records,
        shown: Shown,
        number: Number<'_>,
    ) -> Result<Vec<FromClient>, LinkError> {
        let wanted = self.wanted(records, shown)?;
        if wanted == self.follows {
            return Ok(Vec::new());
        }
        let was = std::mem::replace(&mut self.follows, wanted);
        let follows = self.follows.clone();
        let is_followed = |key: &SessionKey| follows.iter().any(|(of, _)| of == key);
        records.sessions.retain(|key, _| is_followed(key));
        self.of_sessions.retain(|key, _| is_followed(key));
        let mut asks = vec![self.subscribe(number())];
        for one in follows.iter().filter(|one| !was.contains(one)) {
            asks.push(self.read_session(records, *one, number()));
        }
        Ok(asks)
    }

    fn wanted(
        &self,
        records: &Records,
        shown: Shown,
    ) -> Result<Vec<(SessionKey, wire::SessionOn)>, LinkError> {
        let lines = records.host().map(|host| host.sessions());
        let lines = lines.unwrap_or_default();
        let mut wanted = Vec::new();
        for line in &lines {
            let key = line.session.key;
            if line.needs_you > 0 || shown.contains(&Some(key)) {
                let on = wire::SessionOn {
                    host: same(&line.host)?,
                    session: same(&key)?,
                };
                wanted.push((key, on));
            }
        }
        // It may be new, or gone, and then the server says so.
        let unknown = |key: &SessionKey| lines.iter().all(|line| line.session.key != *key);
        for shown in shown.into_iter().flatten().filter(unknown) {
            let on = wire::SessionOn {
                host: self.host,
                session: same(&shown)?,
            };
            wanted.push((shown, on));
        }
        Ok(wanted)
    }

    fn read_session(
        &mut self,
        records: &mut Records,
        (key, on): (SessionKey, wire::SessionOn),
        number: u32,
    ) -> FromClient {
        let mirror = records.sessions.entry(key).or_default();
        if mirror.is_gone() {
            *mirror = Mirror::new();
        }
        // What is here may still be drawn.
        let _ = mirror.missed();
        self.reads.insert(number, Reading::Session(key, None));
        let read = ask::SessionRead {
            request_id: number,
            caller: None,
            session: on.session,
            host: (on.host != self.host).then_some(on.host),
            name: None,
            asked_by: None,
        };
        read.into()
    }

    /// Take in what was said.
    pub(super) fn hear(
        &mut self,
        records: &mut Records,
        message: ToClient,
        number: Number<'_>,
    ) -> Result<Took, LinkError> {
        match message {
            ToClient::HostViewed(part) => self.host_part(records, part, number),
            ToClient::SessionViewed(part) => self.session_part(records, part, number),
            ToClient::EventSent(event) => self.event(records, event, number),
            ToClient::Done(done) if self.reads.contains_key(&done.request_id) => {
                self.reads.remove(&done.request_id);
                Ok(Took::Nothing)
            }
            ToClient::Failed(failed) => {
                let read = failed.request_id.and_then(|id| self.reads.remove(&id));
                let Some(Reading::Session(key, _)) = read else {
                    return Ok(Took::not(failed));
                };
                if let Some(mirror) = records.sessions.get_mut(&key) {
                    let _ = mirror.gone();
                }
                Ok(Took::Records(Vec::new()))
            }
            message => Ok(Took::not(message)),
        }
    }

    fn host_part(
        &mut self,
        records: &mut Records,
        part: HostViewed,
        number: Number<'_>,
    ) -> Result<Took, LinkError> {
        let Some(Reading::Host(whole)) = self.reads.get_mut(&part.request_id) else {
            return Ok(Took::not(part));
        };
        let (is_last, view) = (part.more != Some(true), *part.view);
        let whole = match whole.take() {
            Some(before) if !is_last => return Ok(keep(whole, Box::new(joined(*before, view)))),
            None if !is_last => return Ok(keep(whole, Box::new(view))),
            Some(before) => joined(*before, view),
            None => view,
        };
        self.reads.remove(&part.request_id);
        phase("topology_received");
        let heard = records.host.read(host_read(&whole)?);
        phase("topology_applied");
        Ok(self.host_again(heard, number))
    }

    fn session_part(
        &mut self,
        records: &mut Records,
        part: SessionViewed,
        number: Number<'_>,
    ) -> Result<Took, LinkError> {
        let reading = self.reads.get_mut(&part.request_id);
        let Some(Reading::Session(key, whole)) = reading else {
            return Ok(Took::not(part));
        };
        let key = *key;
        let view = part.view.read();
        let mut view = view.map_err(|why| LinkError::Nonsense(why.to_string()))?;
        // The first has all but the other's blocks.
        if let Some(mut before) = whole.take() {
            before.blocks.append(&mut view.blocks);
            view = *before;
        }
        if part.more == Some(true) {
            return Ok(keep(whole, Box::new(view)));
        }
        self.reads.remove(&part.request_id);
        let read = read(&view)?;
        let mirror = records.sessions.get_mut(&key);
        let heard = mirror.map_or(Heard::Same, |mirror| mirror.read(read));
        Ok(self.session_again(records, key, heard, number))
    }

    fn event(
        &mut self,
        records: &mut Records,
        event: EventSent,
        number: Number<'_>,
    ) -> Result<Took, LinkError> {
        let Some(session) = &event.session else {
            let heard = self.host_event(records, &event);
            return Ok(
                heard.map_or_else(|| Took::not(event), |heard| self.host_again(heard, number))
            );
        };
        let key = same(session)?;
        let heard = self.session_event(records, key, &event);
        Ok(heard.map_or_else(
            || Took::not(event),
            |heard| self.session_again(records, key, heard, number),
        ))
    }

    /// `None`: it is nothing that the lists keep, though it may count.
    fn host_event(&mut self, records: &mut Records, event: &EventSent) -> Option<Heard> {
        let change = event.event.change.known();
        let change = change.map_or(Some(HostChange::Unknown), host_change);
        let is_kept = change.is_some();
        self.of_host.extend(change);
        if event.more == Some(true) {
            return is_kept.then_some(Heard::Same);
        }
        let changes = std::mem::take(&mut self.of_host);
        let heard = match event.live {
            Some(live) => records.host.update(HostUpdate {
                server: self.server,
                live,
                changes,
            }),
            None => records.host.missed(),
        };
        (is_kept || heard == Heard::ReadAgain).then_some(heard)
    }

    /// `None`: it is nothing that the records keep, though it may count.
    fn session_event(
        &mut self,
        records: &mut Records,
        key: SessionKey,
        event: &EventSent,
    ) -> Option<Heard> {
        let mirror = records.sessions.get_mut(&key)?;
        let change = event.event.change.known();
        let told = change.map_or_else(|| vec![Change::Unknown], changes);
        let is_kept = !told.is_empty();
        let gathered = self.of_sessions.entry(key).or_default();
        gathered.extend(told);
        if event.more == Some(true) {
            return is_kept.then_some(Heard::Same);
        }
        let changes = std::mem::take(gathered);
        let at = event.view.map(At::View);
        let heard = match at.or_else(|| event.live.map(At::Live)) {
            Some(at) => mirror.update(Update {
                server: self.server,
                at,
                changes,
            }),
            None => mirror.missed(),
        };
        (is_kept || heard == Heard::ReadAgain).then_some(heard)
    }

    fn host_again(&mut self, heard: Heard, number: Number<'_>) -> Took {
        let again = (heard == Heard::ReadAgain).then(|| self.read_host(number()));
        Took::Records(again.into_iter().collect())
    }

    fn session_again(
        &mut self,
        records: &mut Records,
        key: SessionKey,
        heard: Heard,
        number: Number<'_>,
    ) -> Took {
        let follows = self.follows.iter().find(|(of, _)| *of == key).copied();
        let again = follows.filter(|_| heard == Heard::ReadAgain);
        let again = again.map(|one| self.read_session(records, one, number()));
        Took::Records(again.into_iter().collect())
    }
}

/// Keep it until the rest is here.
fn keep<T>(whole: &mut Option<T>, part: T) -> Took {
    *whole = Some(part);
    Took::Records(Vec::new())
}

fn joined(mut whole: wire::HostView, part: wire::HostView) -> wire::HostView {
    whole.sessions.extend(part.sessions);
    whole.hosts.extend(part.hosts);
    whole.clients.extend(part.clients);
    whole
}
