//! What a client asks, and its answer.

use std::collections::BTreeSet;

use phux_core::block::{Block, BlockKey, Command, Op};
use phux_core::{FreshKeys as _, OperationId, SessionKey, Stamp};
use phux_protocol::ids::StreamId;
use phux_protocol::kinds::Verb;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{
    Apply as ApplyAsked, FromClient, HostRead, Input, Resize, SessionRead, Showing, SizeClaim,
    Subscribe, ViewOpen,
};
use phux_protocol::v2::server::{
    AppliedOk, DeliveryKind, Done, EndWhy, Failure, HostViewed, Pong, SessionViewed, ViewOpened,
    ViewRefused,
};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator;
use phux_resource::creator::{Delivery, InputVerdict, Tag};

use super::calls::has;
use super::client::Client;
use super::host::Server;
use super::same;
use super::sizes::ViewId;
use super::views::{State, View};
use crate::creators::{Apply, Opening};
use crate::edge2::{Moment, No, applied};
use crate::state::OsKeys;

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

/// What sending this takes, and in words. What takes something else for each
/// record, method or view is judged where that is known. Anything new is not
/// for who only looks until it is put here.
const fn takes(message: &FromClient) -> Option<(Verb, &'static str)> {
    match message {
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
        | FromClient::DataRead(_) => None,
        FromClient::LeaseClaim(_) => Some((Verb::Input, "take the keyboard")),
        FromClient::AskAnswer(_) => Some((Verb::Input, "answer it")),
        FromClient::SendInput(_) => Some((Verb::Input, "type into it")),
        FromClient::SizeClaim(_) => Some((Verb::Bind, "say how large it is")),
        FromClient::DetachClients(_) => Some((Verb::Signal, "make other clients leave")),
        FromClient::Seen(_) => Some((Verb::Bind, "say what was seen")),
        _ => Some((Verb::Bind, "do that")),
    }
}

impl Server {
    /// Carry out one message of a client that said hello. `false`: it is
    /// done.
    pub(super) fn hear(&mut self, client: u32, message: FromClient, now: Stamp) -> bool {
        let (request, is_for_another) = heading(&message);
        let operation = match &message {
            FromClient::Apply(ask) => Some(ask.operation),
            FromClient::BlockCall(ask) => Some(ask.operation),
            FromClient::SendInput(ask) => Some(ask.operation),
            _ => None,
        };
        let name = message.spec().name;
        let answer = if matches!(message, FromClient::Detach(_)) {
            return false;
        } else if is_for_another {
            // For another person, which nobody here can be yet. Doing it as
            // the owner would be worse than not at all.
            Err(not_yet("requests for another caller"))
        } else {
            let may = self.may_send(client, &message);
            may.and_then(|()| self.carry_out(client, message, now))
        };
        if let Err(no) = answer {
            if request.is_none() {
                tracing::warn!(name, why = no.message, "a client's message was not taken");
            } else {
                self.say(client, no.failed(request, operation));
            }
        }
        true
    }

    fn may_send(&self, client: u32, message: &FromClient) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        match takes(message) {
            Some((verb, what)) if !one.may.contains(verb) => Err(not_allowed(what)),
            _ => Ok(()),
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

    fn apply(&mut self, client: u32, ask: ApplyAsked, now: Stamp) -> Answer {
        let operation = OperationId::from_bytes(*ask.operation.as_bytes());
        if self.claimed.contains(&operation) {
            return Err(No::used());
        }
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let caller = one.caller.clone();
        // One that core can't read is refused below, in better words.
        let op: Option<Op> = serde_json::to_value(&*ask.op)
            .and_then(serde_json::from_value)
            .ok();
        if let Some(op) = op {
            let command = Command { operation, op };
            let model = self.registry.model();
            let busy = self.young.admit(model, &command, &caller, now);
            busy.map_err(|busy| {
                let mut no = No::new(ErrorCode::ResourceExhausted, "busy", busy.to_string());
                let left = busy.until.as_millis().saturating_sub(now.as_millis());
                no.refusal.again_in_ms = Some(u32::try_from(left).unwrap_or(u32::MAX));
                no
            })?;
        }
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let viewer = one.viewer();
        let asked = Apply {
            operation: ask.operation,
            op: &ask.op,
            options: ask.options.unwrap_or_default(),
            caller: &caller,
            viewer: &viewer,
            may: &|verb, _| one.may_do(verb),
            opening: Opening::default(),
        };
        let asked = self.registry.apply_for(asked, now)?;
        let answer = applied(&asked.applied, self.registry.model(), &viewer)?;
        one.out.say(AppliedOk {
            request_id: ask.request_id,
            applied: Box::new(answer),
        });
        Ok(())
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
        if !has(one.may, &output.watch) {
            return Err(not_allowed(&format!("look at {} here", output.name)));
        }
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
        let looks = ask.only_looks == Some(true) || !one.may.contains(Verb::Input);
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
        let size = ask.size.as_ref().filter(|_| !looks);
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

    fn input(&mut self, id: ViewId, input: Input) {
        // It crossed the end of the view.
        let Some(view) = self.views.all.get(&id) else {
            return;
        };
        let block = view.block;
        let Some(format) = view.input.get(usize::from(input.format)).cloned() else {
            let why = "this view takes no such input";
            return self.refuse_input(id, input.seq, "no_input", why);
        };
        if let Some(no) = self.held_from(block, id.0) {
            return self.refuse_with(id, input.seq, no);
        }
        if input.act.is_typing() {
            self.typed_in(block, id);
        }
        let sent = creator::Input {
            format,
            body: input.bytes.0.into(),
            act: same::act(input.act),
            operation: Some(OperationId::from_bytes(OsKeys.fresh())),
            quiet_ms: None,
        };
        let waiting = match self.registry.input(block, sent) {
            Ok(waiting) => waiting,
            Err(why) => return self.refuse_input(id, input.seq, "not_taken", &why.why),
        };
        let (Some(waiting), Some(host)) = (waiting, self.host()) else {
            return;
        };
        tokio::task::spawn_local(async move {
            let (reason, why) = match waiting.await {
                Ok(InputVerdict::Taken) => return,
                Ok(InputVerdict::Refused { why }) => ("refused", why),
                Ok(InputVerdict::NotTaken) => ("not_taken", "there was no room for it".to_owned()),
                Ok(InputVerdict::Unknown) | Err(_) => {
                    let why = "nobody can tell whether it arrived";
                    ("unknown", why.to_owned())
                }
            };
            host.with(|server, _| server.refuse_input(id, input.seq, reason, &why));
        });
    }

    fn refuse_input(&self, id: ViewId, seq: u64, reason: &str, why: &str) {
        self.refuse_with(id, seq, No::new(ErrorCode::InvalidCommand, reason, why));
    }

    fn refuse_with(&self, id: ViewId, seq: u64, no: No) {
        let refused = ViewRefused {
            stream: id.1,
            input: Some(seq),
            refusal: no.refusal,
            message: no.message,
        };
        self.say(id.0, refused);
    }

    fn resize(&mut self, id: ViewId, resize: &Resize) {
        let Some(view) = self.views.all.get(&id) else {
            return;
        };
        let block = view.block;
        // One that only looks never has a word in it.
        let unit = self.registry.flavor_of(block).map(|flavor| flavor.size);
        let size = unit.filter(|_| !view.input.is_empty());
        let size = size.and_then(|unit| fits(&resize.size, unit).ok());
        if let Some(size) = size {
            self.sized(block, id, size);
        } else {
            let no = No::new(
                ErrorCode::InvalidCommand,
                "wrong_size",
                "that is no size for it",
            );
            let refused = ViewRefused {
                stream: id.1,
                input: None,
                refusal: no.refusal,
                message: no.message,
            };
            self.say(id.0, refused);
        }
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
        let marks = marks.filter(|one| one.may.contains(Verb::Bind));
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
fn fits(size: &wire::Size, unit: creator::SizeUnit) -> Result<creator::Size, No> {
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
