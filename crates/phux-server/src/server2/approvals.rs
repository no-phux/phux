//! What waits until the owner says yes.
//!
//! A grant can have a right that the owner approves each time (`?`). What its
//! client asks with that right is kept here as it came. On a yes it goes the
//! way that every message does, once, as the client that asked and with its
//! grant as that is then; nothing here carries anything out by itself.
//!
//! The owner says yes to what they were shown. So with the message is kept
//! what it [`Reach`]es, and if that is another by then, nothing is done.

use std::collections::BTreeSet;
use std::pin::pin;
use std::rc::Rc;
use std::time::Duration;

use bytes::BytesMut;
use phux_core::block::{BlockKey, CloseTarget, Delta, Model, RunId, TabKey, Transition};
use phux_core::{OperationId, SessionKey, Stamp};
use phux_protocol::approvals::{Approval, Requester};
use phux_protocol::ids::ApprovalId;
use phux_protocol::v2::client::{FromClient, Target};
use phux_protocol::v2::host::{ApprovalsAnswer, ApprovalsAsked, ApproveAsked};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{CallFailed, Refused};
use serde_json::json;
use tokio::sync::Notify;
use tokio_util::task::AbortOnDropHandle;

use super::again::{Again, Read};
use super::asks::{Answer, Head, not_found};
use super::audited::{actor, credential};
use super::client::Client;
use super::host::{Host, Server};
use crate::audit::{self, Kind, Outcome};
use crate::creators::Registry;
use crate::edge2::No;
use crate::state::ApprovalLimits;

mod starts;
mod words;

/// How long a client hears nothing when nothing changes. Then it asks again.
const LISTENS: Duration = Duration::from_secs(60);

/// Most bytes that may wait with one request. A person can't look through more.
const MOST_BYTES: usize = 64 * 1024;

/// What waits, the oldest first.
#[derive(Debug, Default)]
pub(super) struct Approvals {
    held: Vec<Held>,
    /// How often the list was another.
    times: u64,
    changed: Rc<Notify>,
}

impl Approvals {
    /// How many wait.
    pub(super) const fn waiting(&self) -> usize {
        self.held.len()
    }
}

#[derive(Debug)]
struct Held {
    id: ApprovalId,
    client: u32,
    head: Head,
    message: FromClient,
    reach: Reach,
    /// What a start runs, which the owner is shown.
    runs: Option<Read>,
    /// As the owner is shown it.
    shown: Approval,
    /// Gives it up in time.
    _ends: AbortOnDropHandle<()>,
}

/// All that a request names or takes with it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Reach {
    sessions: BTreeSet<SessionKey>,
    tabs: BTreeSet<TabKey>,
    blocks: BTreeSet<(BlockKey, Option<RunId>)>,
    /// The closes that it undoes.
    undone: BTreeSet<OperationId>,
}

impl Reach {
    fn block(&mut self, model: &Model, key: BlockKey) {
        if let Some(block) = model.block(key) {
            let run = block.run.as_ref().map(|run| run.id);
            self.blocks.insert((key, run));
        }
    }

    fn tab(&mut self, model: &Model, key: TabKey) {
        if let Some(tab) = model.tab(key) {
            self.tabs.insert(key);
            for block in tab.blocks() {
                self.block(model, block);
            }
        }
    }

    fn session(&mut self, model: &Model, key: SessionKey) {
        self.sessions.insert(key);
        for tab in model.tabs().filter(|tab| tab.session == key) {
            self.tab(model, tab.key);
        }
        for block in model.blocks_of(key) {
            self.block(model, block.key);
        }
    }

    /// A close that can be undone names only its target. What is bound to that
    /// goes with it when the time is up.
    fn close(&mut self, model: &Model, target: CloseTarget) {
        match target {
            CloseTarget::Session(key) => self.session(model, key),
            CloseTarget::Tab(key) => self.tab(model, key),
            CloseTarget::Block(_) => {}
        }
        for key in model.closed_by(target) {
            self.block(model, key);
        }
    }

    /// What a change of the records touches, of what is there before it.
    fn of_change(model: &Model, change: &Transition) -> Self {
        let mut reach = Self::default();
        for delta in &change.deltas {
            reach.change(model, delta);
        }
        // A session is written anew whenever something in it changes. Only
        // when nothing else does is the change about it.
        if reach.sessions.is_empty() && reach.blocks.is_empty() {
            let written = change.deltas.iter().filter_map(|delta| match delta {
                Delta::PutSession(row) => Some(row.key),
                _ => None,
            });
            reach.sessions = written
                .filter(|key| model.session(*key).is_some())
                .collect();
        }
        reach
    }

    fn change(&mut self, model: &Model, delta: &Delta) {
        match delta {
            Delta::DropSession(key) => self.session(model, *key),
            Delta::PutTab(row) if model.tab(row.key).is_some() => {
                self.tabs.insert(row.key);
            }
            Delta::DropTab(key) => self.tab(model, *key),
            Delta::PutBlock(row) => self.block(model, row.key),
            Delta::DropBlock(key) => self.block(model, *key),
            Delta::PutClose(close) => self.close(model, close.target),
            Delta::DropClose(key) => {
                self.undone.insert(*key);
                for close in model.closes().filter(|close| close.close == *key) {
                    self.close(model, close.target);
                }
            }
            _ => {}
        }
    }
}

/// What a request would do.
#[derive(Debug)]
struct Would {
    reach: Reach,
    /// In words, for a person.
    says: String,
    /// What came with it.
    sent: Option<String>,
}

/// Whether the owner can be asked about it. What is about this moment, such as
/// a lease or what is typed into a view, is refused instead.
pub(super) const fn can_wait(message: &FromClient) -> bool {
    matches!(
        message,
        FromClient::Apply(_)
            | FromClient::BlockCall(_)
            | FromClient::SendInput(_)
            | FromClient::AskAnswer(_)
            | FromClient::DetachClients(_)
    )
}

/// How much a client sent with it.
fn bytes(message: &FromClient) -> usize {
    let mut sent = BytesMut::new();
    let written = message.encode(&mut sent);
    written.map_or(usize::MAX, |()| sent.len())
}

fn denied(reason: &str, why: &str) -> No {
    No::new(ErrorCode::PermissionDenied, reason, why)
}

fn too_many(why: &str) -> No {
    No::new(ErrorCode::ResourceExhausted, "too_many_wait", why)
}

impl Approvals {
    fn changed(&mut self) {
        self.times += 1;
        self.changed.notify_waiters();
    }

    fn check_room(&self, limits: &ApprovalLimits, client: u32, message: &FromClient) -> Answer {
        if bytes(message) > MOST_BYTES {
            return Err(too_many("that is too much for the owner to look through"));
        }
        let held = &self.held;
        let theirs = || held.iter().filter(|held| held.client == client);
        let asked = Head::of(message).operation;
        if asked.is_some() && theirs().any(|held| held.head.operation == asked) {
            return Err(denied("waits", "the owner was asked for that already"));
        }
        let most = |most: u32| usize::try_from(most).unwrap_or(usize::MAX);
        if theirs().count() >= most(limits.max_pending) {
            return Err(too_many("too much of this client waits for the owner"));
        }
        if held.len() >= most(limits.max_total) {
            return Err(too_many("too much waits for the owner"));
        }
        Ok(())
    }

    /// Take one out, for good.
    fn take(&mut self, id: ApprovalId) -> Option<Held> {
        let at = self.held.iter().position(|held| held.id == id)?;
        self.changed();
        Some(self.held.remove(at))
    }
}

fn fresh() -> Result<ApprovalId, No> {
    let mut bytes = [0; 16];
    let filled = getrandom::fill(&mut bytes).ok();
    let id = filled.and_then(|()| ApprovalId::new(bytes));
    id.ok_or_else(|| No::new(ErrorCode::InternalError, "internal", "no fresh id"))
}

impl Server {
    /// Keep what a client asked until the owner decided. It hears nothing
    /// before that.
    pub(super) fn hold(&mut self, client: u32, message: FromClient, now: Stamp) -> Answer {
        let again = match &message {
            FromClient::Apply(ask) => Again::of(ask),
            _ => None,
        };
        match again {
            Some(again) => self.hold_start(client, message, again, now),
            None => self.keep(client, message, None, now),
        }
    }

    fn keep(&mut self, client: u32, message: FromClient, runs: Option<Read>, now: Stamp) -> Answer {
        let limits = self.settings.now().approvals;
        self.approvals.check_room(&limits, client, &message)?;
        let mut would = self.as_approved(client, |server| server.would(client, &message, now))?;
        if let Some(read) = &runs {
            would.sent = Some(words::runs(&read.review.summary));
        }
        starts::check_length(would.sent.as_deref())?;
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let id = fresh()?;
        let within = limits.ttl;
        let shown = Approval {
            id: id.to_string(),
            requester: requester(one),
            method: match &message {
                FromClient::BlockCall(ask) => ask.method.clone(),
                other => other.spec().name.to_owned(),
            },
            signal: None,
            subjects: words::subjects(&would.reach),
            credential: None,
            says: Some(would.says),
            sent: would.sent,
            requested_at_ms: now.as_millis(),
            expires_at_ms: (now.as_millis())
                .saturating_add(u64::try_from(within.as_millis()).unwrap_or(u64::MAX)),
        };
        let Some(host) = self.host() else {
            return Ok(());
        };
        let detail = json!({"id": shown.id, "client": client, "name": one.name});
        record(Kind::ApprovalHeld, Some(one), &shown, Outcome::Held, detail);
        let ends = tokio::task::spawn_local(async move {
            tokio::time::sleep(within).await;
            host.with(|server, _| server.expired(id));
        });
        self.approvals.held.push(Held {
            id,
            client,
            head: Head::of(&message),
            message,
            reach: would.reach,
            runs,
            shown,
            _ends: AbortOnDropHandle::new(ends),
        });
        self.approvals.changed();
        Ok(())
    }

    /// Do a step in which this client has what it only gets with an approval.
    pub(super) fn as_approved<R>(&mut self, client: u32, step: impl FnOnce(&mut Self) -> R) -> R {
        let own = self.clients.get_mut(&client).map(|one| {
            let approved = one.rights.approved(&self.known);
            std::mem::replace(&mut one.rights, approved)
        });
        let done = step(self);
        if let Some((one, own)) = self.clients.get_mut(&client).zip(own) {
            one.rights = own;
            one.rights.follow(&self.known);
            // What the step moved was looked at with the other rights.
            self.withdraw(client);
        }
        done
    }

    /// What it would do now, if it were approved. Changes nothing.
    fn would(&mut self, client: u32, message: &FromClient, now: Stamp) -> Result<Would, No> {
        if let FromClient::Apply(ask) = message {
            self.may_bring(client, ask)?;
            let asked = self.change(client, (ask.clone(), None), now, Registry::would)?;
            let reach = Reach::of_change(&self.known, &asked.applied.transition);
            return Ok(Would {
                says: self.says_change(&asked.command.op, &reach),
                sent: Some(words::sent_with(&asked)?),
                reach,
            });
        }
        self.may_send(client, message)?;
        let mut reach = Reach::default();
        let (block, says, sent) = match message {
            FromClient::BlockCall(ask) => {
                let block = match &*ask.to {
                    Target::Block(block) => Some(*block),
                    Target::Creator(_) | Target::Host => None,
                };
                (block, words::calls(ask), Some(words::text_of(&ask.args)?))
            }
            FromClient::SendInput(ask) => {
                let sent = Some(words::text_of(&ask.input)?);
                (Some(ask.block), "Send input to".to_owned(), sent)
            }
            FromClient::AskAnswer(ask) => {
                let sent = Some(words::json_of(&ask.reply));
                (Some(ask.block), "Answer the question of".to_owned(), sent)
            }
            FromClient::DetachClients(ask) => {
                if let Some(session) = ask.session {
                    let key = SessionKey::from_bytes(*session.as_bytes());
                    reach.sessions.insert(key);
                }
                (None, "Make all other clients leave".to_owned(), None)
            }
            _ => return Err(not_found("that")),
        };
        if let Some(block) = block
            && let Some(one) = self.clients.get(&client)
        {
            let key = self.seen_block(one, block)?.key;
            reach.block(&self.known, key);
        }
        let mut says = self.with_things(&says, &reach);
        if let FromClient::BlockCall(ask) = message
            && let Some(one) = self.clients.get(&client)
            && let Some(named) = self.named_in(one, ask)?
        {
            // What came with it says something else, if whoever asks likes.
            says = format!("{says} with {}", self.block_called(named));
            reach.block(&self.known, named);
        }
        Ok(Would { reach, says, sent })
    }

    /// The owner decided. It is refused when nothing waits under that id any
    /// more, and failed when what was approved could not be done.
    fn decide(&mut self, by: u32, id: ApprovalId, yes: bool, now: Stamp) -> Result<(), CallFailed> {
        let held = self.approvals.take(id);
        let mut held = held.ok_or_else(|| Refused::new("that is decided, withdrawn or too old"))?;
        let ended = if yes { "approved" } else { "denied" };
        let answer = if yes {
            self.do_approved(&mut held, now)
        } else {
            Err(denied("denied", "the owner said no"))
        };
        let not_done = answer.as_ref().err().filter(|_| yes);
        let not_done = not_done.map(|no| no.message.clone());
        record_decided(&held, self.clients.get(&by), ended, not_done.as_deref());
        if let Err(no) = answer {
            self.refuse(held.client, &held.head, no);
        }
        not_done.map_or(Ok(()), |why| {
            let why = format!("approved, but not done: {why}");
            Err(CallFailed::Failed { why })
        })
    }

    fn do_approved(&mut self, held: &mut Held, now: Stamp) -> Answer {
        self.as_approved(held.client, |server| {
            let would = server.would(held.client, &held.message, now)?;
            if would.reach != held.reach {
                let why = "what it would do is no longer what the owner was asked";
                return Err(No::new(ErrorCode::PreconditionFailed, "changed", why));
            }
            if let Some(read) = held.runs.take()
                && let FromClient::Apply(ask) = &held.message
                && let Some(again) = Again::of(ask)
            {
                return server.start_said(held.client, ask.clone(), again, Ok(read), now);
            }
            server.judge(held.client, held.message.clone(), now)
        })
    }

    fn expired(&mut self, id: ApprovalId) {
        if let Some(held) = self.approvals.take(id) {
            record_decided(&held, None, "expired", None);
            let no = denied("expired", "the owner did not answer in time");
            self.refuse(held.client, &held.head, no);
        }
    }

    /// The server is about to be replaced, and the next one can't know what the
    /// owner was shown. Whoever waits hears that it may ask again.
    pub(super) fn refuse_held(&mut self) {
        for held in std::mem::take(&mut self.approvals.held) {
            record_decided(&held, None, "withdrawn", None);
            let no = denied("withdrawn", "the server was upgraded meanwhile; ask again");
            self.refuse(held.client, &held.head, no);
        }
        // Who listens for more hears of it now, and is not waited for.
        self.approvals.changed();
    }

    /// A client left, and with it what it asked.
    pub(super) fn withdraw_approvals_of(&mut self, client: u32) {
        let theirs = |held: &mut Held| held.client == client;
        let gone: Vec<_> = self.approvals.held.extract_if(.., theirs).collect();
        for held in &gone {
            record_decided(held, None, "withdrawn", None);
        }
        if !gone.is_empty() {
            self.approvals.changed();
        }
    }
}

fn record_decided(held: &Held, by: Option<&Client>, ended: &str, not_done: Option<&str>) {
    let outcome = match ended {
        "approved" => Outcome::Approved,
        _ => Outcome::Rejected,
    };
    let detail = json!({
        "id": held.shown.id,
        "ended": ended,
        "not_done": not_done,
        "requester": held.client,
        "client": by.map(|by| by.id),
        "name": by.map(|by| &by.name),
    });
    record(Kind::ApprovalDecided, by, &held.shown, outcome, detail);
}

/// Keep a record of it. What came with it is not in there: it may be secret.
fn record(
    kind: Kind,
    by: Option<&Client>,
    shown: &Approval,
    outcome: Outcome,
    detail: serde_json::Value,
) {
    let target = Some(shown.subjects.join(" "));
    audit::emit(
        kind,
        actor(by),
        shown.method.clone(),
        target,
        outcome,
        detail,
    );
}

fn requester(one: &Client) -> Requester {
    Requester {
        client: one.id,
        credential_id: credential(one),
        client_name: Some(one.name.clone()),
    }
}

/// What waits, once it is another list than the one that was seen.
pub(super) async fn list(host: &Host, ask: ApprovalsAsked) -> ApprovalsAnswer {
    let changed = host.with(|server, _| server.approvals.changed.clone());
    let mut late = pin!(tokio::time::sleep(LISTENS));
    loop {
        let mut again = pin!(changed.notified());
        // From here on it hears of every change.
        again.as_mut().enable();
        let answer = host.with(|server, _| ApprovalsAnswer {
            seen: server.approvals.times,
            approvals: (server.approvals.held.iter())
                .map(|held| held.shown.clone())
                .collect(),
        });
        if ask.seen != Some(answer.seen) {
            return answer;
        }
        tokio::select! {
            () = &mut again => {}
            () = &mut late => return answer,
        }
    }
}

/// The owner decides one. Whoever makes what they agree to may have ended since
/// it was asked for.
pub(super) async fn decide(host: &Host, by: u32, ask: &ApproveAsked) -> Result<(), CallFailed> {
    let id =
        ApprovalId::parse(&ask.id).ok_or_else(|| Refused::new("that is no id of an approval"))?;
    let makers = host.with(|server, _| {
        let mut held = server.approvals.held.iter();
        server.makers_of(&held.find(|held| held.id == id)?.message)
    });
    if let Some(makers) = makers.filter(|_| ask.approve)
        && let Err(why) = host.all_come(&makers).await
    {
        tracing::warn!(why, "what was approved can't be done");
    }
    host.with(|server, now| server.decide(by, id, ask.approve, now))
}

#[cfg(test)]
pub(super) mod tests;
