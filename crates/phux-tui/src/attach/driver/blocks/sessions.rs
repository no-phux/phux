//! Going from one session to another, and making one.
//!
//! The other session comes over a connection of its own, and this client
//! turns to it when all its records are there. So nothing of two sessions is
//! ever mixed, and when it can't be had the person stays where they are.

use std::collections::BTreeMap;

use phux_client::blocks::{Link, LinkError};
use phux_client::rename::check_session_name;
use phux_client_core::blocks::{OpenTab, Own, Request, Tiles};
use phux_core::{Attrs, SessionKey, SessionLifetime};
use phux_protocol::input::InputEvent;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::{AppliedOk, HostViewed};
use tokio::time::timeout;

use super::acts::Go;
use super::away::TRY;
use super::change::About;
use super::face::{Face, Fault};
use super::pane::MOST_WAITING;
use super::{join, shell};
use crate::attach::input_dispatch::pickers::{needs_you, new_session_item};
use crate::attach::resolved;
use crate::render::overlay::{PromptOverlay, SelectItem, SelectList};

/// What this client keeps of the sessions it is not in.
#[derive(Default)]
pub(super) struct Sessions {
    /// The request that a way to another session waits for, and that way.
    goes: Option<(u32, Go)>,
    /// What was typed after it.
    held: Vec<InputEvent>,
    last: Option<SessionKey>,
    /// What was on screen in each one.
    own: BTreeMap<SessionKey, Own>,
}

impl Sessions {
    /// Keep what is typed on the way to another session. `None`: it is kept.
    pub(super) fn hold(&mut self, event: InputEvent) -> Option<InputEvent> {
        if self.goes.is_none() {
            return Some(event);
        }
        if self.held.len() < MOST_WAITING {
            self.held.push(event);
        }
        None
    }

    /// What was typed on the way, once that is over.
    pub(super) fn held(&mut self) -> Vec<InputEvent> {
        if self.goes.is_some() {
            return Vec::new();
        }
        std::mem::take(&mut self.held)
    }

    /// It leads nowhere. What was typed on it is not for this session.
    pub(super) fn stay(&mut self) {
        self.goes = None;
        self.held.clear();
    }

    /// The same, if it is this request that failed.
    pub(super) fn not_there(&mut self, request: u32) {
        if self
            .goes
            .as_ref()
            .is_some_and(|(asked, _)| *asked == request)
        {
            self.stay();
        }
    }

    fn take(&mut self, request: u32) -> Option<Go> {
        let goes = self.goes.take_if(|(asked, _)| *asked == request);
        goes.map(|(_, go)| go)
    }
}

/// One of the host's sessions.
struct Listed {
    key: SessionKey,
    name: String,
    needs_you: u32,
}

/// The host's own sessions by name. The one that takes in what names no other
/// is only there when it holds something.
fn listed(view: &wire::HostView) -> Vec<Listed> {
    let here = view.sessions.iter().filter(|line| {
        line.host == view.host && (line.blocks > 0 || line.session.key != view.intake)
    });
    let mut all: Vec<_> = here
        .map(|line| Listed {
            key: SessionKey::from_bytes(*line.session.key.as_bytes()),
            name: line.session.name.clone(),
            needs_you: line.needs_you,
        })
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

/// The one so many further, round the end.
fn further(all: &[Listed], from: SessionKey, by: isize) -> Option<SessionKey> {
    let at = all.iter().position(|one| one.key == from)?;
    let to = super::look::round(at, by, all.len())?;
    all.get(to).map(|one| one.key)
}

impl Face {
    /// Go to another session, or first ask which.
    pub(super) async fn go(&mut self, to: Go) -> Result<(), Fault> {
        if self.away.is_some() {
            return Ok(());
        }
        let request = match to {
            Go::Last => {
                if let Some(last) = self.sessions.last {
                    self.turn_to(last).await?;
                } else {
                    self.say("There is no session before this one.".to_owned());
                }
                return Ok(());
            }
            Go::New(None) => {
                let prompt = PromptOverlay::new_session(&self.person.theme);
                self.prompt(About::Commands, prompt);
                return Ok(());
            }
            Go::New(Some(ref name)) => {
                if let Err(why) = check_session_name(name) {
                    self.say(format!("That is no name for a session: {why}."));
                    return Ok(());
                }
                let tab = OpenTab::of(shell(self.directory())?);
                let (name, attrs) = (name.clone(), Attrs::default());
                let life = SessionLifetime::Persistent;
                self.ask(&Request::create_session(name, life, attrs, &[tab]))
                    .await?
            }
            Go::Further(_) | Go::Choose | Go::Named(_) => {
                let request_id = self.link.number();
                let read = ask::HostRead {
                    request_id,
                    caller: None,
                    asked_by: None,
                };
                self.link.send(read).await?;
                self.asked.push(request_id);
                request_id
            }
        };
        self.sessions.goes = Some((request, to));
        Ok(())
    }

    /// The host's sessions, which were asked for to go to one.
    pub(super) async fn host_viewed(&mut self, answer: HostViewed) -> Result<(), Fault> {
        self.was_asked(answer.request_id);
        let Some(go) = self.sessions.take(answer.request_id) else {
            return Ok(());
        };
        let (all, here) = (listed(&answer.view), self.place.session);
        let to = match go {
            Go::Further(by) => further(&all, here, by),
            Go::Named(name) => {
                let named = all.iter().find(|one| one.name == name);
                if named.is_none() {
                    self.say(format!("There is no session {name}."));
                }
                named.map(|one| one.key)
            }
            Go::Choose => {
                self.choose_session(all);
                None
            }
            Go::Last | Go::New(_) => None,
        };
        match to {
            Some(to) => self.turn_to(to).await,
            None => Ok(()),
        }
    }

    /// Something was made. If that is the session to go to, go.
    pub(super) async fn made_session(&mut self, done: &AppliedOk) -> Result<(), Fault> {
        if self.sessions.take(done.request_id).is_none() {
            return Ok(());
        }
        match done.applied.session {
            Some(made) => self.turn_to(SessionKey::from_bytes(*made.as_bytes())).await,
            None => Ok(()),
        }
    }

    /// The one on screen first, then those that wait for a person.
    fn choose_session(&mut self, mut all: Vec<Listed>) {
        let here = self.place.session;
        all.sort_by_key(|one| (one.key != here, one.needs_you == 0));
        let row = |one: Listed| {
            let name = toml::Value::String(one.name.clone());
            let args = BTreeMap::from([("name".to_owned(), name)]);
            let item = SelectItem::new(one.name, resolved("switch-session", args));
            match one.needs_you {
                0 => item,
                waiting => item.secondary(needs_you(waiting)),
            }
        };
        let mut rows: Vec<_> = all.into_iter().map(row).collect();
        rows.push(new_session_item());
        let list = SelectList::new("Sessions", rows, &self.person.theme);
        self.dialog.about = Some(About::Commands);
        self.dialog.overlays.push(Box::new(list));
        self.redraw_all();
    }

    /// Show another session from now on, if it can be had.
    async fn turn_to(&mut self, session: SessionKey) -> Result<(), Fault> {
        if session == self.place.session {
            return Ok(());
        }
        let tab = OpenTab::of(shell(None)?);
        let come = async {
            let mut link = Link::connect(&self.place.socket, "phux").await?;
            join(&mut link, session, &tab).await?;
            Ok::<_, LinkError>(link)
        };
        let why = match timeout(TRY, come).await {
            Ok(Ok(link)) => return self.turned_to(session, link).await,
            Ok(Err(why)) => why.to_string(),
            Err(_) => "the server takes too long".to_owned(),
        };
        self.say(format!("That session can't be shown: {why}."));
        Ok(())
    }

    async fn turned_to(&mut self, session: SessionKey, link: Link) -> Result<(), Fault> {
        let mut old = std::mem::replace(&mut self.link, link);
        // It ends with its connection too, if the server does not hear this.
        drop(old.send(ask::Detach {}).await);
        let had = std::mem::replace(&mut self.place.session, session);
        let client = Some(self.link.client());
        let own = self.sessions.own.remove(&session);
        let mut own = own.unwrap_or_else(|| Own::new(client));
        own.set_client(client);
        let left = std::mem::replace(&mut self.own, own);
        self.sessions.own.insert(had, left);
        self.sessions.last = Some(had);
        self.panes.clear();
        self.tiles = Tiles {
            spots: Vec::new(),
            dividers: Vec::new(),
        };
        self.focus = None;
        self.opens = None;
        self.drag = None;
        self.asked.clear();
        self.copying = None;
        self.pointer.taken();
        self.redraw_all();
        // What was typed along with the keys is for a pane of this session.
        self.settle().await?;
        Ok(())
    }
}
