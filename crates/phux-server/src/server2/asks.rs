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
use phux_resource::creator;
use phux_resource::creator::{Delivery, Need, Tag};

use super::approvals::can_wait;
use super::client::Client;
use super::host::Server;
use super::rights::{NEEDS_APPROVAL, On};
use super::same;
use super::views::{State, View};
use crate::edge2::{Moment, No};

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

/// What sending this takes, in words, and of which block. What takes something
/// else for each record, method or view is judged where that is known. Anything
/// new is not for who only looks until it is put here.
const fn takes(message: &FromClient) -> Option<(Verb, &'static str, Option<wire::BlockRef>)> {
    Some(match message {
        FromClient::Hello(_)
        | FromClient::Ping(_)
        | FromClient::Detach(_)
        | FromClient::Apply(_)
        | FromClient::ReceiptRead(_)
        | FromClient::HostRead(_)
        | FromClient::SessionRead(_)
        | FromClient::Resolve(_)
        | FromClient::FlavorsRead(_)
        | FromClient::CreatorsRead(_)
        | FromClient::Subscribe(_)
        | FromClient::ViewOpen(_)
        | FromClient::ViewClose(_)
        | FromClient::ViewUp(_)
        | FromClient::Input(_)
        | FromClient::Resize(_)
        | FromClient::Showing(_)
        | FromClient::BlockRead(_)
        | FromClient::BlockCall(_)
        | FromClient::DataRead(_) => return None,
        FromClient::LeaseClaim(ask) => (Verb::Input, "take the keyboard", Some(ask.block)),
        FromClient::AskAnswer(ask) => (Verb::Input, "answer it", Some(ask.block)),
        FromClient::SendInput(ask) => (Verb::Input, "type into it", Some(ask.block)),
        FromClient::SizeClaim(ask) => (Verb::Bind, "say how large it is", Some(ask.block)),
        FromClient::DetachClients(_) => (Verb::Signal, "make other clients leave", None),
        FromClient::Seen(_) => (Verb::Bind, "say what was seen", None),
        _ => (Verb::Bind, "do that", None),
    })
}

/// What the answer to a message is told by.
#[derive(Debug)]
pub(super) struct Head {
    name: &'static str,
    request: Option<u32>,
    pub(super) operation: Option<wire::OperationId>,
}

impl Head {
    pub(super) const fn of(message: &FromClient) -> Self {
        Self {
            name: message.spec().name,
            request: heading(message).0,
            operation: match message {
                FromClient::Apply(ask) => Some(ask.operation),
                FromClient::BlockCall(ask) => Some(ask.operation),
                FromClient::SendInput(ask) => Some(ask.operation),
                _ => None,
            },
        }
    }
}

impl Server {
    /// Carry out one message of a client that said hello. `false`: it is
    /// done.
    pub(super) fn hear(&mut self, client: u32, message: FromClient, now: Stamp) -> bool {
        if matches!(message, FromClient::Detach(_)) {
            return false;
        }
        let head = Head::of(&message);
        let holds = self
            .clients
            .get(&client)
            .is_some_and(|one| one.rights.holds());
        let kept = (holds && can_wait(&message)).then(|| message.clone());
        let answer = match (self.judge(client, message, now), kept) {
            (Err(no), Some(kept)) if no.refusal.reason == NEEDS_APPROVAL => {
                self.hold(client, kept, now)
            }
            (answer, _) => answer,
        };
        if let Err(no) = answer {
            self.refuse(client, &head, no);
        }
        true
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
        self.carry_out(client, message, now)
    }

    /// Say why a message was not carried out.
    pub(super) fn refuse(&self, client: u32, head: &Head, no: No) {
        if head.request.is_none() {
            let (name, why) = (head.name, no.message);
            tracing::warn!(name, why, "a client's message was not taken");
        } else {
            self.say(client, no.failed(head.request, head.operation));
        }
    }

    pub(super) fn may_send(&self, client: u32, message: &FromClient) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let Some((verb, what, block)) = takes(message) else {
            return Ok(());
        };
        let Some(block) = block else {
            return one.rights.check(&Need::of(&[verb]), On::Host, what);
        };
        let block = self.seen_block(one, block)?;
        let need = self.takes_in(block.key, verb);
        one.rights.check(&need, On::Block(block), what)
    }

    fn carry_out(&mut self, client: u32, message: FromClient, now: Stamp) -> Answer {
        let name = message.spec().name;
        match message {
            FromClient::Ping(ping) => {
                self.say(client, Pong { nonce: ping.nonce });
                Ok(())
            }
            FromClient::Apply(ask) => self.apply(client, &ask, now),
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
            FromClient::Input(input) => {
                self.input((client, input.stream), input);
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
        one.out.say(HostViewed {
            request_id: ask.request_id,
            view: Box::new(view.map_err(|why| broken(&why))?),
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
        let key = SessionKey::from_bytes(*ask.session.as_bytes());
        let view = self.moment().session(key, &one.viewer());
        let view = view.map_err(|why| broken(&why))?;
        one.out.say(SessionViewed {
            request_id: ask.request_id,
            view: Box::new(view.ok_or_else(|| not_found("that session"))?),
            more: None,
        });
        Ok(())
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
        let away = || {
            No::new(
                ErrorCode::NotFound,
                "nothing_to_show",
                "nothing of it is left",
            )
        };
        let (run, state) = run.ok_or_else(away)?;
        let flavor = self.registry.flavor_of(key).ok_or_else(away)?;
        let output = flavor.output(&ask.output);
        let output = output.ok_or_else(|| not_found("that output"))?;
        let what = format!("look at {} here", output.name);
        one.rights.check(&output.watch, On::Block(block), &what)?;
        if output.delivery != Delivery::Stream {
            return Err(not_yet("logs and snapshots"));
        }
        let format = ask.formats.iter().find_map(|wanted| {
            let mut formats = output.formats.iter();
            formats.find(|format| format.as_str() == wanted)
        });
        let format = format.ok_or_else(|| No {
            outcome: Failure::NoFormat,
            ..No::new(ErrorCode::Unsupported, "no_format", "no format in common")
        })?;
        let may = |need: &Need| one.rights.check(need, On::Block(block), "").is_ok();
        let looks = ask.only_looks == Some(true) || !may(&flavor.input_need);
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
            cuts: 0,
            state: State::Behind,
            up: None,
            ending: (!state.may_be_running()).then_some(EndWhy::RunEnded),
        };
        let size = ask.size.as_ref();
        let size = size.filter(|_| !looks && may(&Need::of(&[Verb::Bind])));
        let size = size.map(|size| fits(size, flavor.size)).transpose()?;
        let stream = StreamId::new(one.streams + 1).ok_or_else(missing)?;
        let id = (client, stream);
        self.say(
            client,
            ViewOpened {
                request_id: ask.request_id,
                stream,
                delivery: DeliveryKind::Stream,
                format: view.format.to_string(),
                run: wire::RunId(run.0),
                input: view.input.iter().map(Tag::to_string).collect(),
                log: None,
            },
        );
        if let Some(one) = self.clients.get_mut(&client) {
            one.streams = stream.get();
        }
        self.views.all.insert(id, view);
        if let Some(size) = size {
            self.sized(key, id, size);
        }
        self.draw(id);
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
        };
        let visible = showing.visible.unwrap_or_default().into_iter();
        let visible: BTreeSet<_> = visible
            .map(|block| BlockKey::from_bytes(*block.as_bytes()))
            .collect();
        let news = self.live.client(line);
        self.announce(&news);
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

/// A size a block of this unit can have.
pub(super) fn fits(size: &wire::Size, unit: creator::SizeUnit) -> Result<creator::Size, No> {
    let size = same::size_of(size).filter(|size| {
        size.unit == unit
            && (1..=10_000).contains(&size.width)
            && (1..=10_000).contains(&size.height)
    });
    let no = || {
        No::new(
            ErrorCode::InvalidCommand,
            "wrong_size",
            "that is no size for it",
        )
    };
    size.ok_or_else(no)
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
