//! A computer over protocol 2, as a phone shows it: a session, one of its
//! blocks on the screen, and what waits for the person.
//!
//! Nothing here asks what kind a block is. One whose picture comes is drawn,
//! and any other has its card. The view of 1.x beside it knows nothing of
//! this, and this nothing of that one.
//!
//! [`Computer`] keeps the connection in the background. [`Two::poll`] takes
//! what it says, once for each turn of the app, and never waits.

use std::collections::{BTreeMap, VecDeque};

use phux_client::blocks::{Became, Computer, News, Once, State};
use phux_client_core::blocks::{HostView, Own, Request, SessionLine, SessionView, title};
use phux_core::SessionKey;
use phux_core::block::{BlockKey, TabKey};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{FromClient, Hold, Showing, SizeClaim, ViewClose};
use phux_protocol::v2::host::{AWAY, AwayAsked, JSON};
use phux_protocol::v2::server::ToClient;

pub(crate) mod approvals;
pub(crate) mod changes;
mod chat;
mod files;
pub(crate) mod find;
pub(crate) mod given;
pub(crate) mod inbox;
mod linked;
mod names;
pub(crate) mod pane;
pub(crate) mod paper;
mod peek;
mod ports;
mod talk;

use approvals::Approvals;
use changes::{Closed, Going};
use chat::Chat;
use given::What;
use inbox::Answers;
use linked::Linked;
use pane::Pane;
use peek::Peek;
use ports::Pages;

/// One computer over protocol 2, and what this phone shows of it.
#[derive(Debug)]
pub(crate) struct Two {
    pub(crate) computer: Computer,
    /// What this phone calls it.
    pub(crate) name: String,
    session: Option<SessionKey>,
    /// Rises when the screen goes to another tab or session.
    page: u64,
    own: Own,
    /// A block to go to once its session is here.
    wish: Option<BlockKey>,
    /// Something new that this phone goes to.
    going: Option<Going>,
    pub(crate) pane: Option<Pane>,
    pub(crate) answers: Answers,
    pub(crate) approvals: Approvals,
    pub(crate) linked: Linked,
    pages: Pages,
    peek: Peek,
    chat: Chat,
    /// One that this one leads to is on the screen.
    rests: bool,
    /// What was given and is not known to be done.
    owed: BTreeMap<wire::OperationId, What>,
    /// Files on their way, and the request with a piece of the first.
    files: VecDeque<files::File>,
    piece: Option<u32>,
    /// What the server was last told is on this screen.
    said: Option<Showing>,
    /// How many panes there were, to tell one's frames from another's.
    panes: u32,
    /// Whether a person can see the app.
    seen: bool,
    /// How often it answered since it was opened.
    came: u64,
    /// How often its records were news.
    read: u64,
    /// The request to say elsewhere what waits. Nobody asked for it by hand,
    /// so a refusal of it is not for the screen.
    away: Option<u32>,
}

/// What a turn brought.
#[derive(Debug, Default)]
pub(crate) struct Turn {
    /// Something on screen is another.
    pub(crate) changed: bool,
    /// Another block is on the screen, or none.
    pub(crate) moved: bool,
    /// What did not work, in the words for a person.
    pub(crate) refused: Vec<String>,
    /// The same of what the person said aloud, with their words.
    pub(crate) unheard: Vec<(String, String)>,
    /// This phone came to something new that it asked for.
    pub(crate) arrived: bool,
    /// Something closes, which can be taken back.
    pub(crate) closed: Option<Closed>,
    /// Drafts whose fate is known, by their numbers.
    pub(crate) drafts: Vec<(u64, Became)>,
}

impl Two {
    pub(crate) fn new(computer: Computer, name: String) -> Self {
        Self {
            computer,
            name,
            session: None,
            page: 0,
            own: Own::new(None),
            wish: None,
            going: None,
            pane: None,
            answers: Answers::default(),
            approvals: Approvals::default(),
            linked: Linked::default(),
            pages: Pages::default(),
            peek: Peek::default(),
            chat: Chat::default(),
            rests: false,
            owed: BTreeMap::new(),
            files: VecDeque::new(),
            piece: None,
            said: None,
            panes: 0,
            seen: true,
            came: 0,
            read: 0,
            away: None,
        }
    }

    /// Take what happened, and see that the server knows what is shown at
    /// which size.
    pub(crate) fn poll(&mut self, size: Option<&wire::Size>) -> Turn {
        let mut turn = Turn::default();
        let place = if self.rests {
            self.on_it()
        } else {
            String::new()
        };
        for news in self.computer.news() {
            turn.changed = true;
            self.hear(news, &place, &mut turn);
        }
        self.give_up_files(&place, &mut turn.refused);
        if let Some(closed) = &mut turn.closed {
            closed.name.push_str(&place);
        }
        turn.changed |= !turn.refused.is_empty();
        if turn.changed {
            self.settle(&mut turn);
        }
        if let Some(size) = size {
            self.fit(size);
        }
        turn
    }

    /// `place`: how to name this computer, where another one is on the screen.
    fn hear(&mut self, news: News, place: &str, turn: &mut Turn) {
        match news {
            News::Here => {
                if let State::Here(welcome) = self.computer.state() {
                    self.own.set_client(Some(welcome.client));
                }
                self.came += 1;
                self.said = None;
                self.peek.forget();
                self.read_chat();
                self.leave_view();
                self.push_file_again();
                self.listen_for_approvals(None);
            }
            News::Away => self.leave_view(),
            News::Records => self.read += 1,
            News::Became { operation, how } => {
                self.follow(operation, &how, turn);
                self.became(operation, how, place, turn);
            }
            News::Said(message) => self.said_to_us(&message, place, turn),
        }
    }

    /// The connection that the view was on is gone.
    fn leave_view(&mut self) {
        if let Some(pane) = &mut self.pane {
            pane.shown.leave();
            pane.claimed &= pane.has_our_size();
        }
    }

    fn said_to_us(&mut self, message: &ToClient, place: &str, turn: &mut Turn) {
        let taken = self.pane.as_mut().is_some_and(|pane| pane.hear(message));
        if taken && matches!(message, ToClient::ViewOpened(_)) {
            self.claim_again();
        }
        if taken {
            return;
        }
        if self.hear_approvals(message)
            || self.hear_linked(message)
            || self.hear_pages(message)
            || self.hear_peek(message)
            || self.hear_chat(message)
        {
            return;
        }
        if self.hear_file(message, place, &mut turn.refused) {
            return;
        }
        match message {
            // The person was gone from it before it was there.
            ToClient::ViewOpened(opened) => {
                let stream = opened.stream;
                self.computer.say(ViewClose { stream });
            }
            ToClient::Failed(failed)
                if failed.request_id.is_some() && failed.request_id == self.away => {}
            ToClient::Failed(failed) => turn.refused.push(failed.message.clone()),
            _ => {}
        }
    }

    /// Follow the records: which session, which block.
    fn settle(&mut self, turn: &mut Turn) {
        turn.arrived |= self.arrive();
        self.choose_session();
        let Some(session) = self.session else {
            turn.moved = self.pane.take().is_some();
            return;
        };
        let (own, wish) = (&mut self.own, &mut self.wish);
        let block = self.computer.records(|records| {
            let view = records.session(session)?;
            own.settle(view);
            if let Some(block) = wish.take() {
                own.focus_when_here(view, block);
            }
            own.focused(view)
        });
        turn.moved |= self.go_to(block);
        self.follow_chat();
        self.answers.keep(&self.computer);
        self.tell_showing();
    }

    /// Stay in the session on screen while it exists. Else the one this
    /// person looked at last, or the first.
    fn choose_session(&mut self) {
        let session = self.session;
        let next = self.computer.records(|records| {
            let host = records.host()?;
            let here = |line: &&_| is_here(host, line);
            let lines: Vec<_> = host.sessions().into_iter().filter(here).collect();
            if session.is_some_and(|key| lines.iter().any(|line| line.session.key == key)) {
                return session;
            }
            // An empty one has nothing to look at, and every server has one
            // from its first day.
            let mut full = lines.iter().filter(|line| line.blocks > 0);
            let last = full.clone().filter(|line| line.shown_at.is_some());
            let last = last.max_by_key(|line| line.shown_at);
            last.or_else(|| full.next()).map(|line| line.session.key)
        });
        // Without lists nothing is known yet: what is shown stays.
        let Some(next) = next else { return };
        if session != Some(next) {
            self.show_session(next);
        }
    }

    /// Go to a session that the person chose.
    pub(crate) fn pick_session(&mut self, session: SessionKey) -> Turn {
        self.going = None;
        self.show_session(session);
        self.settled()
    }

    /// Go to a session. Its blocks come with its records.
    fn show_session(&mut self, session: SessionKey) {
        if self.session == Some(session) {
            return;
        }
        self.session = Some(session);
        self.page += 1;
        let us = match self.computer.state() {
            State::Here(welcome) => Some(welcome.client),
            _ => None,
        };
        self.own = Own::new(us);
        self.wish = None;
        self.computer.show(Some(session));
    }

    /// Go to a block, in whichever session it is.
    pub(crate) fn show_block(&mut self, session: SessionKey, block: BlockKey) -> Turn {
        self.going = None;
        self.show_session(session);
        self.wish = Some(block);
        self.settled()
    }

    /// Go to a tab of the session on screen, as it was left.
    pub(crate) fn show_tab(&mut self, tab: TabKey) -> Turn {
        self.going = None;
        if self.tab() != Some(tab) {
            self.page += 1;
        }
        let own = &mut self.own;
        if let Some(session) = self.session {
            self.computer.records(|records| {
                let view = records.session(session);
                view.is_some_and(|view| own.show_tab(view, tab))
            });
        }
        self.settled()
    }

    /// Go to another block of the tab on screen, as to a page beside it.
    pub(crate) fn show_next(&mut self, block: BlockKey) -> Turn {
        let Some(session) = self.session else {
            return Turn::default();
        };
        self.page += 1;
        self.show_block(session, block)
    }

    /// The tab on the screen.
    pub(crate) fn tab(&self) -> Option<TabKey> {
        self.look(|view, own| view.tab_of(own.focused(view)?))
            .flatten()
    }

    /// Which page the screen is on, to tell one from the next.
    pub(crate) const fn page(&self) -> u64 {
        self.page
    }

    /// Follow what the person chose.
    pub(crate) fn settled(&mut self) -> Turn {
        let mut turn = Turn {
            changed: true,
            ..Turn::default()
        };
        self.settle(&mut turn);
        turn
    }

    /// Whether another block is on screen than before.
    fn go_to(&mut self, block: Option<BlockKey>) -> bool {
        if self.pane.as_ref().map(|pane| pane.block) == block {
            return false;
        }
        self.close_pane();
        self.panes = self.panes.wrapping_add(1);
        self.pane = block.and_then(|block| Pane::new(block, self.panes));
        true
    }

    fn close_pane(&mut self) {
        let Some(mut pane) = self.pane.take() else {
            return;
        };
        if pane.claimed {
            self.claim(pane.block, Hold::Release);
        }
        if let Some(close) = pane.shown.leave() {
            self.computer.say(close);
        }
    }

    /// See that the view is open and has this phone's size.
    fn fit(&mut self, size: &wire::Size) {
        let (Some(session), Some(block)) = (self.session, self.pane.as_ref().map(|p| p.block))
        else {
            return;
        };
        let (State::Here(welcome), Some(pane)) = (self.computer.state(), self.pane.as_mut()) else {
            return;
        };
        let Some(of) = self.computer.records(|records| {
            let view = records.session(session)?;
            Some(phux_client_core::shown::Of::now(view, block))
        }) else {
            return;
        };
        let at = block_ref(welcome.host, block);
        pane.you = welcome.you.as_deref().and_then(paper::name_of);
        if let Some(message) = pane.fit(size, of, || self.computer.number(), at)
            && !self.computer.say(message)
        {
            pane.shown.leave();
        }
    }

    /// Tell the server what is on this screen, when it is something else.
    fn tell_showing(&mut self) {
        let Some(session) = self.session else { return };
        let own = &self.own;
        let seen = self.seen;
        let now = self.computer.records(|records| {
            let view = records.session(session)?;
            let block = own.focused(view);
            let visible = block.filter(|_| seen).into_iter().map(block_key).collect();
            let tab = block.and_then(|block| view.tab_of(block));
            Some(Showing {
                session: Some(wire::SessionKey::from_bytes(*session.as_bytes())),
                tab: tab.map(|tab| wire::TabKey::from_bytes(*tab.as_bytes())),
                block: block.map(block_key),
                zoomed: None,
                visible: Some(visible),
            })
        });
        let Some(now) = now.filter(|now| self.said.as_ref() != Some(now)) else {
            return;
        };
        if self.computer.say(now.clone()) {
            self.said = Some(now);
        }
    }

    /// Whether a person can see the app now. What is new while they can't
    /// stays unseen.
    pub(crate) fn set_seen(&mut self, seen: bool) {
        if std::mem::replace(&mut self.seen, seen) != seen {
            self.tell_showing();
        }
    }

    /// Another computer, which this one leads to, comes on the screen.
    pub(crate) fn rest(&mut self) {
        self.rests = true;
        self.close_pane();
        self.set_seen(false);
    }

    /// Back on the screen, as it was left.
    pub(crate) fn wake(&mut self) -> Turn {
        self.rests = false;
        self.settled()
    }

    /// Have the block drawn at this phone's size for everybody, or give that
    /// back.
    pub(crate) fn claim_size(&mut self, take: bool) {
        let Some(pane) = &mut self.pane else { return };
        pane.claimed = take;
        let block = pane.block;
        self.claim(block, if take { Hold::Take } else { Hold::Release });
    }

    /// A view that was opened again has no claim yet. The person did not give
    /// theirs back, and nobody else had the size when the connection broke.
    fn claim_again(&self) {
        if let Some(pane) = self.pane.as_ref().filter(|pane| pane.claimed) {
            self.claim(pane.block, Hold::Take);
        }
    }

    fn claim(&self, block: BlockKey, claim: Hold) {
        let State::Here(welcome) = self.computer.state() else {
            return;
        };
        self.computer.say(SizeClaim {
            request_id: self.computer.number(),
            caller: None,
            block: block_ref(welcome.host, block),
            claim,
            asked_by: None,
        });
    }

    /// Change something of the blocks, tabs or sessions, once.
    pub(crate) fn change(&mut self, request: Request) {
        self.once(What::Change, Once::Change(request));
    }

    /// The session on screen, by its key.
    pub(crate) const fn session(&self) -> Option<SessionKey> {
        self.session
    }

    /// What is chosen in the session on screen.
    pub(crate) const fn own(&self) -> &Own {
        &self.own
    }

    /// Look at the session on screen and at what is chosen in it.
    pub(crate) fn look<T>(&self, look: impl FnOnce(&SessionView, &Own) -> T) -> Option<T> {
        let session = self.session?;
        self.computer
            .records(|records| Some(look(records.session(session)?, &self.own)))
    }

    /// What the block on the screen is called.
    pub(crate) fn title(&self) -> Option<String> {
        self.look(|view, own| Some(title(view, own.focused(view)?)))?
    }

    /// What is being done while it does not answer.
    pub(crate) const fn looking(&self) -> &'static str {
        if self.came > 0 {
            "Reconnecting to"
        } else {
            "Connecting to"
        }
    }

    /// Whether it answers now.
    pub(crate) fn is_here(&self) -> bool {
        matches!(self.computer.state(), State::Here(_))
    }

    /// How often it answered, to tell one connection from the next.
    pub(crate) const fn came(&self) -> u64 {
        self.came
    }

    /// How often its records were news, to tell when they may have changed.
    pub(crate) const fn read(&self) -> u64 {
        self.read
    }

    /// Ask it to say what waits at `to` once this connection is gone. False:
    /// it does not answer.
    pub(crate) fn goes_away(&mut self, device: &str, to: serde_json::Value) -> bool {
        let ask = AwayAsked {
            device: device.to_owned(),
            to: Some(to),
        };
        let Ok(args) = serde_json::to_vec(&ask) else {
            return false;
        };
        let args = wire::Opaque::new(JSON, args);
        self.away = self.computer.call(wire::Target::Host, AWAY, args);
        self.away.is_some()
    }

    /// How the connection to it is, on the ladder of every mark.
    pub(crate) fn link_state(&self) -> phux_design::State {
        match self.computer.state() {
            State::Here(_) => phux_design::State::Done,
            State::Looking { .. } => phux_design::State::Working,
            State::Old | State::Refused(_) => phux_design::State::Failed,
        }
    }

    /// How many blocks and approvals wait for a person, on the whole computer.
    pub(crate) fn needs_you(&self) -> u64 {
        let blocks = self
            .computer
            .records(|records| records.host().map_or(0, HostView::needs_you));
        blocks + self.approvals.list().len() as u64
    }
}

/// Whether a session is one of this host. Those of linked ones are in its
/// lists too, and only a link to them reaches their blocks.
pub(crate) fn is_here(host: &HostView, line: &SessionLine) -> bool {
    line.host == host.host()
}

/// Whether a list of sessions has it. Where new things land that name no
/// session is not worth a line while it is empty.
pub(crate) fn is_listed(host: &HostView, line: &SessionLine) -> bool {
    let is_empty = line.blocks == 0 && line.session.key == host.intake();
    is_here(host, line) && !is_empty
}

pub(crate) const fn block_key(block: BlockKey) -> wire::BlockKey {
    wire::BlockKey::from_bytes(*block.as_bytes())
}

pub(crate) const fn block_ref(host: wire::HostKey, block: BlockKey) -> wire::BlockRef {
    let block = block_key(block);
    wire::BlockRef { host, block }
}

/// What fitting a view may have to say.
pub(crate) type Say = FromClient;

#[cfg(test)]
pub(crate) mod scene;
#[cfg(test)]
mod tests;
