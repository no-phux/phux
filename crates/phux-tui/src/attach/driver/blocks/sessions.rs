//! Going from one session to another, and making one.
//!
//! The other session comes over a connection of its own, and this client
//! turns to it when all its records are there. So nothing of two sessions is
//! ever mixed, and when it can't be had the person stays where they are.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError};
use phux_client::rename::check_session_name;
use phux_client_core::blocks::{OpenTab, Own, Request, Tiles};
use phux_core::{Attrs, SessionKey, SessionLifetime};
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::KeyAction;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::{AppliedOk, HostViewed};
use tokio::time::{Instant, sleep_until, timeout};

use super::acts::Go;
use super::away::TRY;
use super::change::{About, plain};
use super::face::{Face, Fault};
use super::next::Typing;
use super::{Left, join, shell};
use crate::attach::input_dispatch::pickers::{needs_you, new_session_item};
use crate::attach::resolved;
use crate::attach::tty_input::TtyInput;
use crate::render::overlay::{PromptOverlay, SelectItem, SelectList};
use phux_client_core::shown::MOST_WAITING;

/// How long the terminal has to be quiet until all that was typed is read.
const QUIET: Duration = Duration::from_millis(20);

/// What was asked of the server to go to another session.
struct Asked {
    request: u32,
    go: Go,
    until: Instant,
}

/// Another session on its way here, or why it can't be had.
type Comes = Pin<Box<dyn Future<Output = Way>>>;

/// How a way to another session goes on.
pub(super) enum Way {
    /// It is here.
    Came(SessionKey, Box<Link>),
    /// It leads nowhere.
    Not(String),
}

/// A way that led nowhere. Nothing of what was typed on it is for the
/// session on screen, which is why that is dropped until all of it is read.
struct Lost {
    why: String,
    dropped: bool,
}

/// What this client keeps of the sessions it is not in.
#[derive(Default)]
pub(super) struct Sessions {
    goes: Option<Asked>,
    comes: Option<Comes>,
    lost: Option<Lost>,
    /// What was typed on the way.
    held: Vec<InputEvent>,
    last: Option<SessionKey>,
    /// What was on screen in each one.
    own: BTreeMap<SessionKey, Own>,
}

impl Sessions {
    /// Whether another session is on its way.
    pub(super) const fn is_going(&self) -> bool {
        self.goes.is_some() || self.comes.is_some()
    }

    pub(super) const fn is_lost(&self) -> bool {
        self.lost.is_some()
    }

    /// Keep what is typed on the way to another session, or drop it when the
    /// way led nowhere. What is for the session on screen is returned.
    pub(super) fn hold(&mut self, event: InputEvent) -> Option<InputEvent> {
        if let Some(lost) = &mut self.lost {
            lost.dropped |= is_typed(&event);
            return None;
        }
        if !self.is_going() {
            return Some(event);
        }
        if self.held.len() < MOST_WAITING {
            self.held.push(event);
        }
        None
    }

    /// What was typed on the way, once that is over.
    pub(super) fn held(&mut self) -> Vec<InputEvent> {
        if self.is_going() {
            return Vec::new();
        }
        std::mem::take(&mut self.held)
    }

    /// Wait for what comes of the way, if there is one.
    pub(super) async fn next(&mut self) -> Way {
        if let Some(comes) = &mut self.comes {
            return comes.await;
        }
        match &self.goes {
            Some(asked) => sleep_until(asked.until).await,
            None => std::future::pending().await,
        }
        Way::Not("The server takes too long.".to_owned())
    }

    fn take(&mut self, request: u32) -> Option<Go> {
        let goes = self.goes.take_if(|asked| asked.request == request);
        goes.map(|asked| asked.go)
    }
}

/// Whether someone would miss it.
fn is_typed(event: &InputEvent) -> bool {
    match event {
        InputEvent::Key(key) => key.action != KeyAction::Release,
        event => matches!(event, InputEvent::Paste(_)),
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
                    self.come(last)?;
                } else {
                    self.stay("There is no session before this one.".to_owned());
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
                    self.stay(format!("That is no name for a session: {why}."));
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
                request_id
            }
        };
        self.sessions.goes = Some(Asked {
            request,
            go: to,
            until: Instant::now() + TRY,
        });
        Ok(())
    }

    /// The host's sessions, which were asked for to go to one.
    pub(super) fn host_viewed(&mut self, answer: &HostViewed) -> Result<(), Fault> {
        let Some(go) = self.sessions.take(answer.request_id) else {
            return Ok(());
        };
        let (all, here) = (listed(&answer.view), self.place.session);
        let to = match go {
            Go::Further(by) => further(&all, here, by)
                .ok_or_else(|| "This session is not in the server's list.".to_owned()),
            Go::Named(name) => {
                let named = all.iter().find(|one| one.name == name);
                let named = named.map(|one| one.key);
                named.ok_or_else(|| format!("There is no session {}.", plain(&name)))
            }
            Go::Choose => {
                self.choose_session(all);
                return Ok(());
            }
            // Nobody reads the list for these.
            Go::Last | Go::New(_) => return Ok(()),
        };
        match to {
            Ok(to) => self.come(to),
            Err(why) => {
                self.stay(why);
                Ok(())
            }
        }
    }

    /// Something was made. If that is the session to go to, go.
    pub(super) fn made_session(&mut self, done: &AppliedOk) -> Result<(), Fault> {
        if self.sessions.take(done.request_id).is_none() {
            return Ok(());
        }
        if let Some(made) = done.applied.session {
            return self.come(SessionKey::from_bytes(*made.as_bytes()));
        }
        self.stay("The server does not say which session it made.".to_owned());
        Ok(())
    }

    /// The one on screen first, then those that wait for a person.
    fn choose_session(&mut self, mut all: Vec<Listed>) {
        let here = self.place.session;
        all.sort_by_key(|one| (one.key != here, one.needs_you == 0));
        let row = |one: Listed| {
            let name = toml::Value::String(one.name.clone());
            let args = BTreeMap::from([("name".to_owned(), name)]);
            let item = SelectItem::new(plain(&one.name), resolved("switch-session", args));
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

    /// Have another session come. The one on screen already is there.
    fn come(&mut self, session: SessionKey) -> Result<(), Fault> {
        if session == self.place.session {
            return Ok(());
        }
        let tab = OpenTab::of(shell(None)?);
        let socket = self.place.socket.clone();
        self.sessions.comes = Some(Box::pin(async move {
            let come = async {
                let mut link = Link::connect(&socket, "phux").await?;
                join(&mut link, session, &tab).await?;
                Ok::<_, LinkError>(link)
            };
            let why = match timeout(TRY, come).await {
                Ok(Ok(link)) => return Way::Came(session, Box::new(link)),
                Ok(Err(why)) => why.to_string(),
                Err(_) => "the server takes too long".to_owned(),
            };
            Way::Not(format!("Can't go there: {why}."))
        }));
        Ok(())
    }

    /// What came of the way to another session.
    pub(super) async fn went(&mut self, way: Way) -> Result<Option<Left>, Fault> {
        self.sessions.comes = None;
        match way {
            Way::Came(session, link) => self.turn_to(session, *link).await?,
            Way::Not(why) => self.stay(why),
        }
        self.go_on().await
    }

    /// No other session comes. The person hears why once everything they
    /// typed for it is read: see [`Self::leave_out`].
    pub(super) fn stay(&mut self, why: String) {
        self.sessions.goes = None;
        self.sessions.comes = None;
        let held = std::mem::take(&mut self.sessions.held);
        self.sessions.lost = Some(Lost {
            why,
            dropped: held.iter().any(is_typed),
        });
    }

    /// The server refused something. Whether that was for another session.
    pub(super) fn no_way(&mut self, request: u32, why: &str) -> bool {
        let is_it = self.sessions.take(request).is_some();
        if is_it {
            self.was_asked(request);
            self.stay(format!("That did not work: {why}."));
        }
        is_it
    }

    /// Read what was typed for a session that does not come, and drop it. It
    /// would run in the wrong one.
    pub(super) async fn leave_out(
        &mut self,
        input: &mut TtyInput,
        typing: &mut Typing,
    ) -> Result<Option<Left>, Fault> {
        typing.escape = None;
        while let Ok(read) = timeout(QUIET, input.read(&mut typing.bytes)).await {
            let read = read?;
            if read == 0 {
                return Ok(Some(Left::Told));
            }
            let left = self
                .typed(typing.parser.feed(&typing.bytes[..read]))
                .await?;
            crate::attach::cursor_shape::hear_cursor_shape(&mut typing.parser);
            if left.is_some() {
                return Ok(left);
            }
        }
        let left = self.typed(typing.parser.flush()).await?;
        if let Some(lost) = self.sessions.lost.take() {
            let typed = if lost.dropped {
                " What was typed for it is left out."
            } else {
                ""
            };
            self.say(format!("{}{typed}", lost.why));
        }
        Ok(left)
    }

    async fn turn_to(&mut self, session: SessionKey, link: Link) -> Result<(), Fault> {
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
