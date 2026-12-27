//! What a client asks, and its answer.

use std::collections::BTreeSet;

use phux_core::block::{Block, BlockKey};
use phux_core::{SessionKey, Stamp};
use phux_protocol::ids::StreamId;
use phux_protocol::kinds::Verb;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{
    FromClient, HostRead, SessionRead, Showing, SizeClaim, Subscribe, ViewOpen,
};
use phux_protocol::v2::server::{
    DeliveryKind, Done, EndWhy, Failure, HostViewed, Pong, SessionViewed, ViewOpened,
};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{Delivery, Flavor, Need, OutputSpec, Tag};

use super::approvals::can_wait;
use super::audited::Deed;
use super::client::Client;
use super::handover::TooMany;
use super::host::Server;
use super::makers::CREATOR_AWAY;
use super::rights::{NEEDS_APPROVAL, On};
use super::same;
use super::shown::Drawn;
use super::sizes::fits;
use super::views::{Pace, State, UP_BYTES, View};
use crate::edge2::{Moment, No};
use crate::state::now_stamp;

pub(super) type Answer = Result<(), No>;

pub(super) fn not_found(what: &str) -> No {
    No::new(
        ErrorCode::NotFound,
        "not_found",
        format!("{what} does not exist"),
    )
}

pub(super) fn not_yet(what: &str) -> No {
    let why = format!("this server does not do {what} yet");
    No::new(ErrorCode::Unsupported, "not_yet", why)
}

pub(super) fn not_allowed(what: &str) -> No {
    let why = format!("you may not {what}");
    No::new(ErrorCode::PermissionDenied, "not_allowed", why)
}

/// What the answer to a message is told by.
#[derive(Debug)]
pub(super) struct Head {
    name: &'static str,
    /// The method, which says more than that one was called.
    method: Option<String>,
    request: Option<u32>,
    pub(super) operation: Option<wire::OperationId>,
}

impl Head {
    pub(super) fn of(message: &FromClient) -> Self {
        Self {
            name: message.spec().name,
            method: match message {
                FromClient::BlockRead(ask) => Some(ask.method.clone()),
                FromClient::BlockCall(ask) => Some(ask.method.clone()),
                _ => None,
            },
            request: heading(message).0,
            operation: match message {
                FromClient::Apply(ask) => Some(ask.operation),
                FromClient::BlockCall(ask) => Some(ask.operation),
                FromClient::SendInput(ask) => Some(ask.operation),
                FromClient::AskAnswer(ask) => Some(ask.operation),
                _ => None,
            },
        }
    }
}

impl Server {
    /// Carry out one message of a client that said hello. `false`: it is
    /// done.
    pub(super) fn hear(&mut self, client: u32, message: FromClient, now: Stamp) -> bool {
        let message = match self.heard_now(client, message) {
            Ok(Some(message)) => message,
            Ok(None) => return true,
            Err(TooMany) => return false,
        };
        if matches!(message, FromClient::Detach(_)) {
            return false;
        }
        let head = Head::of(&message);
        let starts = matches!(message, FromClient::Apply(_)).then(|| message.clone());
        if let Err(no) = self.do_or_hold(client, message, now) {
            let starts = starts.filter(|_| no.refusal.reason == CREATOR_AWAY);
            match starts.and_then(|asks| Some((self.makers_of(&asks)?, asks))) {
                Some((makers, asks)) => self.once_there(client, head, makers, asks),
                None => self.refuse(client, &head, no),
            }
        }
        true
    }

    /// Carry it out, or keep it for the owner if only they can allow it.
    pub(super) fn do_or_hold(&mut self, client: u32, message: FromClient, now: Stamp) -> Answer {
        let one = self.clients.get(&client);
        let holds = one.is_some_and(|one| one.rights.holds());
        let kept = (holds && can_wait(&message)).then(|| message.clone());
        match (self.judge(client, message, now), kept) {
            // Whoever names no close hears that there is none, also when there
            // is one that it may undo with an approval.
            (Err(no), Some(kept))
                if [NEEDS_APPROVAL, "nothing_to_undo"].contains(&&*no.refusal.reason) =>
            {
                self.hold(client, kept, now)
            }
            (answer, _) => answer,
        }
    }

    /// Carry it out if this client may.
    pub(super) fn judge(&mut self, client: u32, message: FromClient, now: Stamp) -> Answer {
        let (_, is_for_another) = heading(&message);
        if is_for_another {
            // For another person, which nobody here can be yet. Doing it as
            // the owner would be worse than not at all.
            return Err(not_yet("requests for another caller"));
        }
        self.may_send(client, &message)?;
        let deed = Deed::of(&message);
        self.carry_out(client, message, now)?;
        if let Some(deed) = deed {
            self.record(client, deed);
        }
        Ok(())
    }

    /// Say why a message was not carried out.
    pub(super) fn refuse(&self, client: u32, head: &Head, no: No) {
        self.record_refused(client, head.method.as_deref().unwrap_or(head.name), &no);
        if head.request.is_none() {
            let (name, why) = (head.name, no.message);
            tracing::warn!(name, why, "a client's message was not taken");
        } else {
            self.say(client, no.failed(head.request, head.operation));
        }
    }

    fn carry_out(&mut self, client: u32, message: FromClient, now: Stamp) -> Answer {
        let name = message.spec().name;
        match message {
            FromClient::Ping(ping) => {
                self.say(client, Pong { nonce: ping.nonce });
                Ok(())
            }
            FromClient::Apply(ask) => self.apply(client, ask, now),
            FromClient::HostRead(ask) => self.host_read(client, &ask),
            FromClient::SessionRead(ask) => self.session_read(client, &ask),
            FromClient::Subscribe(ask) => self.subscribe(client, ask),
            FromClient::ViewOpen(ask) => self.view_open(client, &ask),
            FromClient::ViewClose(ask) => {
                self.end_view((client, ask.stream), EndWhy::Asked, None);
                Ok(())
            }
            FromClient::ViewUp(up) => {
                self.view_up((client, up.stream), up.bytes.0);
                Ok(())
            }
            FromClient::ViewShown(shown) => {
                self.shown((client, shown.stream), shown.cut);
                Ok(())
            }
            FromClient::Input(input) => {
                self.input((client, input.stream), &input);
                Ok(())
            }
            FromClient::Resize(resize) => {
                self.resize((client, resize.stream), &resize);
                Ok(())
            }
            FromClient::Showing(showing) => {
                self.showing(client, showing);
                Ok(())
            }
            FromClient::SizeClaim(ask) => self.size_claim(client, &ask),
            FromClient::LeaseClaim(ask) => self.lease_claim(client, &ask, now),
            FromClient::Resolve(ask) => self
                .clients
                .get(&client)
                .map_or(Ok(()), |one| self.resolve(one, &ask)),
            FromClient::FlavorsRead(ask) => self.flavors_read(client, &ask),
            FromClient::CreatorsRead(ask) => self.creators_read(client, &ask),
            FromClient::SendInput(ask) => self.send_input(client, ask),
            FromClient::BlockRead(ask) => self.use_method(client, ask.into()),
            FromClient::BlockCall(ask) => self.use_method(client, ask.into()),
            FromClient::Seen(ask) => {
                if let Some(one) = self.clients.get(&client) {
                    let news = self.live.seen(&self.known, &one.viewer(), &ask.looked, now);
                    self.announce(&news);
                }
                self.done(client, ask.request_id);
                Ok(())
            }
            FromClient::ReceiptRead(ask) => self.receipt_read(client, &ask),
            FromClient::DetachClients(ask) => self.dismiss(client, &ask),
            FromClient::AskAnswer(ask) => self.answer(client, &ask, now),
            FromClient::DataRead(ask) => self.data_read(client, &ask),
            FromClient::DataWrite(ask) => self.data_write(client, &ask),
            _ => Err(not_yet(name)),
        }
    }

    pub(super) fn say(&self, client: u32, message: impl Into<wire::ToClient>) {
        if let Some(client) = self.clients.get(&client) {
            client.out.say(message);
        }
    }

    pub(super) fn done(&self, client: u32, request_id: u32) {
        let done = Done {
            request_id,
            operation: None,
        };
        self.say(client, done);
    }

    pub(super) const fn moment(&self) -> Moment<'_> {
        Moment {
            model: &self.known,
            live: &self.live,
            server: self.id,
        }
    }

    fn host_read(&self, client: u32, ask: &HostRead) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let view = self.moment().host(&self.name, &one.viewer());
        let mut view = view.map_err(|why| broken(&why))?;
        self.say_shown(one, &mut view);
        let always = self.settings.now().first.always;
        // Who may not see it is not told of it.
        view.opens = always.filter(|name| {
            one.viewer().sees_all() || view.sessions.iter().any(|line| line.session.name == *name)
        });
        one.out.say(HostViewed {
            request_id: ask.request_id,
            view: Box::new(view),
            more: None,
        });
        Ok(())
    }

    fn session_read(&self, client: u32, ask: &SessionRead) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        if ask.host.is_some_and(|host| !self.is_here(host)) {
            return Err(not_found("that host"));
        }
        let (moment, viewer) = (self.moment(), one.viewer());
        // A key that is gone is not found, whatever name comes with it.
        let key = *ask.session.as_bytes();
        let key = match &ask.name {
            Some(name) if key == [0; 16] => self.meant(one, name),
            _ => Some(SessionKey::from_bytes(key)),
        };
        let key = key.ok_or_else(|| not_found("that session"))?;
        let view = moment.session(key, &viewer).map_err(|why| broken(&why))?;
        let mut view = view.ok_or_else(|| not_found("that session"))?;
        view.last_shown = self.last_shown(one, key, &view);
        one.out.say(SessionViewed {
            request_id: ask.request_id,
            view: view.written().map_err(|why| broken(&why))?,
            more: None,
        });
        Ok(())
    }

    /// The session called `name`, or the one for whoever names none. When the
    /// config has one for that and it is not there, there is none: the client
    /// asks for it to be made.
    fn meant(&self, one: &Client, name: &str) -> Option<SessionKey> {
        let (moment, viewer, shown) = (self.moment(), one.viewer(), self.shown_to(one));
        if name.is_empty()
            && let Some(always) = self.settings.now().first.always
        {
            let found = moment.meant(&always, &viewer, &shown);
            // Who may not see it goes where they may.
            if found.is_some() || viewer.sees_all() {
                return found;
            }
        }
        moment.meant(name, &viewer, &shown)
    }

    fn is_here(&self, host: wire::HostKey) -> bool {
        host.as_bytes() == self.known.host().as_bytes()
    }

    fn subscribe(&mut self, client: u32, ask: Subscribe) -> Answer {
        if !ask.to.blocks.is_empty() {
            return Err(not_yet("subscriptions to one block"));
        }
        if ask.to.sessions.iter().any(|on| !self.is_here(on.host)) {
            return Err(not_found("that host"));
        }
        if let Some(client) = self.clients.get_mut(&client) {
            client.wants = *ask.to;
        }
        self.done(client, ask.request_id);
        Ok(())
    }

    /// The block a client named, if there is one it may know of.
    pub(super) fn seen_block(&self, client: &Client, asked: wire::BlockRef) -> Result<&Block, No> {
        let key = BlockKey::from_bytes(*asked.block.as_bytes());
        let block = self.known.block(key).filter(|_| self.is_here(asked.host));
        let block = block.filter(|block| client.viewer().sees_row(block));
        block.ok_or_else(|| not_found("that block"))
    }

    fn size_claim(&mut self, client: u32, ask: &SizeClaim) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let block = self.seen_block(one, ask.block)?.key;
        if !self.claimed(block, client, ask.claim) {
            let why = "this client does not show that block at a size of its own";
            return Err(No::new(ErrorCode::InvalidCommand, "not_shown", why));
        }
        self.done(client, ask.request_id);
        Ok(())
    }

    fn view_open(&mut self, client: u32, ask: &ViewOpen) -> Answer {
        let missing = || not_found("that block");
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let block = self.seen_block(one, ask.block)?;
        let key = block.key;
        let run = block.run.as_ref().map(|run| (run.id, run.state));
        let away = || self.nothing_of(key);
        let (run, run_state) = run.ok_or_else(away)?;
        let flavor = self.registry.flavor_of(key).ok_or_else(away)?;
        let (output, format) = to_show(flavor, ask)?;
        let what = format!("look at {} here", output.name);
        one.rights.check(&output.watch, On::Block(block), &what)?;
        let (state, delivery) = match output.delivery {
            Delivery::Stream => (State::Behind, DeliveryKind::Stream),
            Delivery::Snapshot => (State::Shows(0), DeliveryKind::Snapshot),
            Delivery::Log => return Err(not_yet("logs")),
        };
        let paced = delivery == DeliveryKind::Snapshot && ask.answers == Some(true);
        let may = |need: &Need| one.rights.check(need, On::Block(block), "").is_ok();
        let looks = ask.only_looks == Some(true) || !may(&flavor.input_need);
        let up = ask.up.as_ref().filter(|up| up.0.len() <= UP_BYTES);
        let view = View {
            block: key,
            run,
            output: output.name.clone(),
            format: format.clone(),
            input: if looks {
                Vec::new()
            } else {
                flavor.input.clone()
            },
            looks,
            gives_way: ask.gives_way == Some(true),
            cuts: 0,
            pace: paced.then(Pace::new),
            state,
            turn: 0,
            missed: false,
            up: up.map(|up| up.0.clone().into()),
            ending: (!run_state.may_be_running()).then_some(EndWhy::RunEnded),
        };
        // A client learns only now what the block counts its size in.
        let sizes = !looks && may(&Need::of(&[Verb::Bind]));
        let size = ask.size.as_ref().filter(|_| sizes);
        let size = size.and_then(|size| same::size_of(size, ask.scale));
        let size = size.filter(|size| size.unit == flavor.size);
        let size = size.map(|size| fits(size, flavor.size)).transpose()?;
        let stream = StreamId::new(one.streams + 1).ok_or_else(missing)?;
        let id = (client, stream);
        self.say(
            client,
            ViewOpened {
                request_id: ask.request_id,
                stream,
                delivery,
                format: view.format.to_string(),
                run: wire::RunId(run.0),
                input: view.input.iter().map(Tag::to_string).collect(),
                log: None,
            },
        );
        if let Some(one) = self.clients.get_mut(&client) {
            one.streams = stream.get();
        }
        self.looks(&view, true);
        self.views.all.insert(id, view);
        if let Some(size) = size {
            self.sized(key, id, size);
        }
        self.begin(id);
        Ok(())
    }

    fn showing(&mut self, client: u32, showing: Showing) {
        let Some(one) = self.clients.get(&client) else {
            return;
        };
        let here = |block| wire::BlockRef {
            host: wire::HostKey::from_bytes(*self.known.host().as_bytes()),
            block,
        };
        let line = wire::ClientLine {
            client: one.reference().into(),
            platform: one.platform.clone(),
            session: showing.session,
            tab: showing.tab,
            block: showing.block.map(here),
            zoomed: showing.zoomed,
            features: one.features.clone(),
        };
        let shown = Drawn {
            session: showing.session,
            tab: showing.tab,
            block: showing.block,
            is_unseen: showing.visible.as_ref().is_some_and(Vec::is_empty),
        };
        let visible = showing.visible.unwrap_or_default().into_iter();
        let visible: BTreeSet<_> = visible
            .map(|block| BlockKey::from_bytes(*block.as_bytes()))
            .collect();
        let news = self.live.client(line);
        self.announce(&news);
        self.shows(client, shown, now_stamp());
        // A person's looking takes marks away for all of their clients.
        let marks = self.clients.get(&client);
        let marks = marks.filter(|one| one.rights.on(On::Host).has(Verb::Bind));
        let seen = marks.map(|one| {
            let viewer = one.viewer();
            self.live.showing(&self.known, client, &viewer, visible)
        });
        if let Some(news) = seen {
            self.announce(&news);
        }
    }
}

/// The output a client asks for, and the format it gets it in. One that names
/// none wants whatever there is to look at: the first that is in a format it
/// knows.
fn to_show<'a>(flavor: &'a Flavor, ask: &ViewOpen) -> Result<(&'a OutputSpec, &'a Tag), No> {
    let outputs = flavor.outputs.iter();
    let wanted: Vec<_> = if ask.output.is_empty() {
        outputs
            .filter(|one| one.delivery != Delivery::Log)
            .collect()
    } else {
        outputs.filter(|one| one.name == *ask.output).collect()
    };
    if wanted.is_empty() {
        return Err(not_found("that output"));
    }
    let known = |output: &'a OutputSpec| {
        ask.formats.iter().find_map(|wanted| {
            let mut formats = output.formats.iter();
            formats.find(|format| format.as_str() == wanted)
        })
    };
    let found = wanted.iter().find_map(|one| Some((*one, known(one)?)));
    found.ok_or_else(|| {
        let formats = wanted.iter().flat_map(|one| &one.formats);
        let formats: Vec<_> = formats.map(Tag::as_str).collect();
        let why = format!("it comes as {}", formats.join(" or "));
        No {
            outcome: Failure::NoFormat,
            ..No::new(ErrorCode::Unsupported, "no_format", why)
        }
    })
}

/// The number to answer with, and whether it is asked for someone other than
/// whoever connected.
const fn heading(message: &FromClient) -> (Option<u32>, bool) {
    macro_rules! read {
        ($($name:ident)*) => {
            match message {
                $(FromClient::$name(ask) => (
                    Some(ask.request_id),
                    ask.caller.is_some() || ask.asked_by.is_some(),
                ),)*
                FromClient::CallerAttach(ask) => (Some(ask.request_id), true),
                FromClient::CallerDetach(ask) => (Some(ask.request_id), true),
                FromClient::AgentRegister(ask) => (Some(ask.request_id), true),
                _ => (None, false),
            }
        };
    }
    read!(Apply ReceiptRead HostRead SessionRead Resolve FlavorsRead CreatorsRead Subscribe
        ViewOpen SendInput SizeClaim LeaseClaim Seen DetachClients Show BlockRead BlockCall AskAnswer DataRead
        DataWrite)
}

pub(super) fn broken(why: &impl std::fmt::Display) -> No {
    No::new(ErrorCode::InternalError, "internal", why.to_string())
}
