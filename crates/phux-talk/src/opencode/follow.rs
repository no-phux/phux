//! Follows a session: connects, reads, and then takes in what happens.
//!
//! The stream is opened first and waits while everything is read, so nothing
//! is missed. What happened before the reading comes twice then, and does
//! nothing the second time.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use hyper::StatusCode;
use phux_protocol::v2::talk::{Phase, State};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use super::Shared;
use super::begin::Begins;
use super::event::{self, Event, What};
use super::http::{Events, Failed, Said, segment};
use super::message::{Model, name};
use super::parts::Parts;
use super::read::{Data, Info, Session};
use crate::picture::Picture;
use crate::{News, Question};

/// How long changes are joined.
const JOINED_FOR: Duration = Duration::from_millis(40);
/// Most events that wait while something is read. `OpenCode` waits after that,
/// and at last ends the stream.
const EVENTS: usize = 4096;
/// How long the stream may take to say that it is up.
const UP_WITHIN: Duration = Duration::from_secs(10);
/// How long to wait before connecting again, at first and at most.
const AGAIN: (Duration, Duration) = (Duration::from_millis(250), Duration::from_secs(4));

/// Follow the session, and never end.
pub(super) async fn run(shared: Rc<Shared>, news: mpsc::Sender<News>) {
    let mut follow = Follow {
        shared,
        news,
        picture: Picture::default(),
        parts: Parts::default(),
        about: About::default(),
        works: BTreeSet::new(),
        number: None,
        told: Untold::default(),
    };
    let mut again = AGAIN.0;
    loop {
        let over = match follow.join().await {
            Ok((events, _reader)) => {
                again = AGAIN.0;
                follow.live(events).await
            }
            Err(over) => over,
        };
        if follow.tell_over(over).await {
            return std::future::pending().await;
        }
        sleep(again).await;
        again = (again * 2).min(AGAIN.1);
    }
}

/// Why it goes no further.
#[derive(Debug)]
pub(super) enum Over {
    /// It may again.
    Away(String),
    /// It never will.
    Refused(String),
}

impl From<Failed> for Over {
    fn from(failed: Failed) -> Self {
        let why = failed.to_string();
        match failed {
            Failed::Refused { status, .. } if status == StatusCode::FORBIDDEN => Self::Refused(why),
            _ => Self::Away(why),
        }
    }
}

/// What the stream brought.
#[derive(Debug)]
enum Heard {
    Event(Box<Event>),
    /// Something that was too large to be read.
    Large,
}

/// What a state says of a session beside whether it is reached.
#[derive(Debug, Default)]
struct About {
    title: Option<String>,
    agent: Option<String>,
    model: Option<Model>,
}

/// What is to be told.
#[derive(Debug, Default)]
struct Untold {
    /// How it is, as far as anybody was told.
    phase: Option<Phase>,
    cut: bool,
    asks: bool,
    /// The questions that were told last. `None` when that is to be done anew.
    asked: Option<Vec<Question>>,
    /// When the changes are to be told.
    changes: Option<Instant>,
}

struct Follow {
    shared: Rc<Shared>,
    news: mpsc::Sender<News>,
    picture: Picture,
    parts: Parts,
    about: About,
    /// Those of its sessions whose agent works.
    works: BTreeSet<String>,
    /// The number of the last event of the session that had one.
    number: Option<u64>,
    told: Untold,
}

/// Reads the stream as long as it is held.
type Reader = JoinSet<()>;

async fn listen(mut events: Events, root: String, to: mpsc::Sender<Heard>) {
    while let Some(said) = events.next().await {
        let heard = match said {
            Said::Large => Heard::Large,
            Said::Event(line) => match event::read(&line) {
                Some(event) if event.matters_to(&root) => Heard::Event(Box::new(event)),
                _ => continue,
            },
        };
        if to.send(heard).await.is_err() {
            return;
        }
    }
}

/// Wait until the stream says that nothing is missed from here on.
async fn is_up(events: &mut Events) -> bool {
    let up = async {
        while let Some(said) = events.next().await {
            if matches!(said, Said::Event(line) if event::is_connected(&line)) {
                return true;
            }
        }
        false
    };
    timeout(UP_WITHIN, up).await.unwrap_or(false)
}

impl Follow {
    /// Connect and read all there is.
    async fn join(&mut self) -> Result<(mpsc::Receiver<Heard>, Reader), Over> {
        let info = self.shared.http.get::<Info>("/info").await;
        let version = match info {
            Ok(info) => name(&info.version),
            Err(Failed::Refused { status, .. }) if status == StatusCode::NOT_FOUND => "1".into(),
            Err(failed) => return Err(failed.into()),
        };
        if version.split('.').next() != Some("2") {
            let why = format!("phux talks with OpenCode 2, and this is OpenCode {version}");
            return Err(Over::Refused(why));
        }
        let mut events = self.shared.http.events().await?;
        if !is_up(&mut events).await {
            return Err(Failed::Lost.into());
        }
        let (to, heard) = mpsc::channel(EVENTS);
        let mut reader = Reader::new();
        reader.spawn_local(listen(events, self.shared.root.clone(), to));
        self.read().await?;
        Ok((heard, reader))
    }

    /// Read all there is. The messages come last: what the agent took from what
    /// waits meanwhile is in one of both, or in both.
    async fn read(&mut self) -> Result<(), Over> {
        let shared = Rc::clone(&self.shared);
        let Some(session) = self.session().await? else {
            self.is_not_begun();
            return Ok(());
        };
        self.works = shared.active().await?.into_iter().collect();
        let mut asks = vec![shared.root.as_str()];
        asks.extend(
            self.works
                .iter()
                .map(String::as_str)
                .filter(|one| *one != shared.root),
        );
        for session in &asks {
            shared.read_asks(session).await?;
        }
        // Not before: a person may answer or stop while this reads.
        shared.asks.borrow_mut().keep_of(&asks);
        let waiting = shared.read_waiting().await?;
        let said = shared.read_messages(session.revert.as_ref()).await?;
        self.about = About {
            title: session.title,
            agent: session.agent.or_else(|| said.agent.clone()),
            model: session.model.or_else(|| said.model.clone()),
        };
        let older = said.older;
        self.picture.begin(said.entries(), older);
        for entry in waiting {
            if self.picture.get(&entry.id).is_none() {
                self.picture.put(entry);
            }
        }
        self.is_read();
        Ok(())
    }

    /// The session, or `None` when the first message is still to begin it.
    async fn session(&self) -> Result<Option<Session>, Over> {
        let shared = &self.shared;
        let begins = shared.begins.as_ref();
        let path = format!("/session/{}", segment(&shared.root));
        match shared.http.get::<Data<Session>>(&path).await {
            Ok(session) => {
                if let Some(begins) = begins {
                    begins.is_there();
                }
                Ok(Some(session.data))
            }
            Err(Failed::Refused {
                status: StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST,
                ..
            }) => {
                if begins.is_some_and(Begins::may_be_missing) {
                    Ok(None)
                } else {
                    Err(gone())
                }
            }
            Err(failed) => Err(failed.into()),
        }
    }

    /// There is nothing but how it will begin.
    fn is_not_begun(&mut self) {
        self.works.clear();
        self.shared.asks.borrow_mut().clear();
        let with = self.shared.begins.as_ref().map(|begins| &begins.with);
        self.about = About {
            title: None,
            agent: with.map(|with| with.agent.clone()),
            model: with.map(|with| Model::from(&with.model)),
        };
        self.picture.begin(Vec::new(), false);
        self.is_read();
    }

    /// The picture is another one, and is to be told.
    fn is_read(&mut self) {
        self.parts = Parts::default();
        self.number = None;
        self.told.cut = true;
        self.told.asks = true;
        self.told.asked = None;
        self.is_live();
    }

    /// Take in what happens until the connection ends.
    async fn live(&mut self, mut events: mpsc::Receiver<Heard>) -> Over {
        let shared = Rc::clone(&self.shared);
        let news = self.news.clone();
        loop {
            let due = self.due();
            let now = Instant::now();
            tokio::select! {
                heard = events.recv() => {
                    let done = match heard {
                        Some(Heard::Event(event)) => self.hear(*event).await,
                        Some(Heard::Large) => self.read().await,
                        None => Err(Failed::Lost.into()),
                    };
                    if let Err(over) = done {
                        return over;
                    }
                }
                () = shared.answered.notified() => self.told.asks = true,
                room = news.reserve(), if due.is_some_and(|due| due <= now) => match room {
                    Ok(room) => {
                        if let Some(news) = self.next_news() {
                            room.send(news);
                        }
                    }
                    // Nobody listens. Who does the works ends it.
                    Err(_) => return std::future::pending().await,
                },
                () = sleep_until(due.unwrap_or(now)), if due.is_some_and(|due| due > now) => {}
            }
        }
    }

    async fn hear(&mut self, event: Event) -> Result<(), Over> {
        let Event {
            session,
            number,
            what,
        } = event;
        if session == self.shared.root {
            return self.hear_root(number, what).await;
        }
        if let What::Created(parent) = what {
            // One of a parent that is not known is looked for when it does something.
            let is_ours = parent.map_or(Some(false), |parent| self.shared.known(&parent));
            if let Some(is_ours) = is_ours {
                self.shared.know(session, is_ours);
            }
            return Ok(());
        }
        if self.shared.is_ours(&session).await? {
            self.hear_any(&session, what).await?;
        }
        Ok(())
    }

    /// What may happen in each session of the talk.
    async fn hear_any(&mut self, session: &str, what: What) -> Result<(), Over> {
        let shared = Rc::clone(&self.shared);
        match what {
            What::Works => {
                self.works.insert(session.to_owned());
            }
            What::Rests { .. } => {
                self.works.remove(session);
                // Nobody says that a question went with it.
                if shared.asks.borrow().has_of(session) {
                    shared.read_asks(session).await?;
                }
            }
            What::Asks(permission) => {
                let is_child = session != shared.root;
                let around = shared.around(&permission).await?;
                let mut asks = shared.asks.borrow_mut();
                asks.permission(permission, around, is_child);
            }
            What::AsksForm(form) => shared.asks.borrow_mut().form(form),
            What::Answered(id) => shared.asks.borrow_mut().remove(&id),
            _ => return Ok(()),
        }
        self.told.asks = true;
        self.is_live();
        Ok(())
    }

    async fn hear_root(&mut self, number: Option<u64>, what: What) -> Result<(), Over> {
        let missed = self.missed(number);
        match what {
            // It may have been removed here, to begin anew.
            What::Deleted if self.shared.begins.is_some() => return self.read().await,
            What::Deleted => return Err(gone()),
            What::All | What::Created(_) => return self.read().await,
            What::Newest => return self.read_newest().await,
            What::Title(title) => self.about.title = Some(title),
            What::Agent(agent) => self.about.agent = Some(agent),
            What::Model(model) => self.about.model = Some(model),
            What::Step { agent, model } => {
                self.about.agent = self.about.agent.take().or(agent);
                self.about.model = self.about.model.take().or(model);
            }
            What::Taken(id) => self.taken(&id).await?,
            What::Rests { well } => {
                self.hear_any(&self.shared.root.clone(), what).await?;
                if !well || self.picture.is_open() {
                    return self.read_newest().await;
                }
            }
            What::Works | What::Asks(_) | What::AsksForm(_) | What::Answered(_) => {
                self.hear_any(&self.shared.root.clone(), what).await?;
            }
            what => self.parts.hear(&mut self.picture, what),
        }
        if missed {
            return self.read_newest().await;
        }
        self.is_live();
        Ok(())
    }

    /// Whether the stream left out something of the session. `OpenCode` keeps a
    /// few of its own notes to itself, so this alone is no reason to begin anew.
    fn missed(&mut self, number: Option<u64>) -> bool {
        let Some(number) = number else {
            return false;
        };
        let last = self.number.replace(number);
        last.is_some_and(|last| number > last + 1)
    }

    /// The agent took what waited.
    async fn taken(&mut self, id: &str) -> Result<(), Over> {
        let waited = self.picture.get(id).cloned();
        let taken = match waited {
            None => self.shared.read_message(id).await?,
            Some(entry) if !entry.queued => return Ok(()),
            Some(mut entry) => {
                entry.queued = false;
                vec![entry]
            }
        };
        for entry in taken {
            self.picture.put(entry);
        }
        Ok(())
    }

    /// Read the newest messages, and all when they do not follow what is here.
    async fn read_newest(&mut self) -> Result<(), Over> {
        let newest = self.shared.read_newest().await?;
        if !self.picture.newest(newest) {
            return self.read().await;
        }
        self.is_live();
        Ok(())
    }

    fn state(&self, phase: Phase, why: Option<&str>) -> State {
        let title = self.about.title.as_deref().map(name);
        State {
            phase,
            why: why.map(name),
            busy: phase == Phase::Live && !self.works.is_empty(),
            title: title.filter(|title| !title.is_empty()),
            agent: self.about.agent.as_deref().map(name),
            model: self.about.model.as_ref().map(Model::label),
        }
    }

    /// Say how it is, as long as it is connected.
    fn is_live(&mut self) {
        let state = self.state(Phase::Live, None);
        self.picture.set_state(state);
    }

    /// When the next news are to go.
    fn due(&mut self) -> Option<Instant> {
        if self.told.cut || self.told.asks {
            return Some(Instant::now());
        }
        if self.told.changes.is_none() && self.picture.has_news() {
            self.told.changes = Some(Instant::now() + JOINED_FOR);
        }
        self.told.changes
    }

    fn next_news(&mut self) -> Option<News> {
        if std::mem::take(&mut self.told.cut) {
            let cut = self.picture.cut();
            self.told.phase = Some(cut.state.phase);
            self.told.changes = None;
            return Some(News::Cut(cut));
        }
        if std::mem::take(&mut self.told.asks) {
            let asked = self.shared.asks.borrow().questions();
            if self.told.asked.as_ref() == Some(&asked) {
                return None;
            }
            self.told.asked = Some(asked.clone());
            return Some(News::Questions(asked));
        }
        let changes = self.picture.changes();
        if !self.picture.has_news() {
            self.told.changes = None;
        }
        (!changes.is_empty()).then(|| News::Changes(changes))
    }

    /// Say that it goes no further now, and whether that is for good.
    async fn tell_over(&mut self, over: Over) -> bool {
        let (phase, why) = match over {
            Over::Away(why) => (Phase::Away, why),
            Over::Refused(why) => (Phase::Refused, why),
        };
        let is_last = phase == Phase::Refused;
        if is_last {
            *self.shared.refused.borrow_mut() = Some(why.clone());
        }
        self.shared.asks.borrow_mut().clear();
        self.works.clear();
        let state = self.state(phase, Some(&why));
        self.picture.set_state(state);
        let told = self.told.phase.replace(phase);
        self.told.cut |= told.is_none();
        self.told.asks = told == Some(Phase::Live);
        self.told.asked = None;
        while self.due().is_some() {
            let Ok(room) = self.news.clone().reserve_owned().await else {
                return is_last;
            };
            if let Some(news) = self.next_news() {
                room.send(news);
            }
        }
        is_last
    }
}

fn gone() -> Over {
    Over::Refused("this session is not there any more".to_owned())
}
