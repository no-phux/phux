//! What clients do that the audit log keeps.

use phux_core::actor::PrincipalId;
use phux_core::block::{BlockKey, CloseTarget, Delta, Op, Transition};
use phux_protocol::v2::DataAt;
use phux_protocol::v2::client::{FromClient, Hold, LeaseClaim, Target};
use phux_protocol::wire::frame::ErrorCode;
use serde_json::{Value, json};

use super::client::Client;
use super::host::Server;
use crate::audit::{self, AuditActor, Entry, Kind, Outcome, Transport};
use crate::edge2::No;
use crate::policy::principal_name;

/// Most of what one change touched that is named. How much it was is there.
const NAMED: usize = 32;

/// What it proved to be, unless it is the owner at this computer.
pub(super) fn credential(one: &Client) -> Option<String> {
    let principal = &one.caller.actor.principal;
    matches!(principal, PrincipalId::Credential(_)).then(|| principal_name(principal).to_owned())
}

/// Who did it. Nobody is the server itself.
pub(super) fn actor(one: Option<&Client>) -> AuditActor {
    one.map_or_else(AuditActor::server, |one| one.actor.clone())
}

/// One thing that a client did, for the log.
#[derive(Debug)]
pub(super) struct Deed {
    kind: Kind,
    action: String,
    target: Option<String>,
    /// More of it, but never what was typed, copied or answered.
    more: Value,
    /// It changed nothing, so many of the owner's become one record.
    only_reads: bool,
}

impl Deed {
    fn new(kind: Kind, action: impl Into<String>, target: Option<String>) -> Self {
        Self {
            kind,
            action: action.into(),
            target,
            more: json!({}),
            only_reads: false,
        }
    }

    fn change(action: impl Into<String>, target: Option<String>) -> Self {
        Self::new(Kind::Command, action, target)
    }

    fn read(action: impl Into<String>, target: Option<String>) -> Self {
        Self {
            only_reads: true,
            ..Self::change(action, target)
        }
    }

    fn with(self, more: Value) -> Self {
        Self { more, ..self }
    }

    /// What `message` does. Nothing for what a client says all the time, such
    /// as keys, sizes and what it shows, and for what is kept where more is
    /// known of it: a change ([`Self::applied`]) and a call.
    pub(super) fn of(message: &FromClient) -> Option<Self> {
        let name = message.spec().name;
        Some(match message {
            FromClient::HostRead(_)
            | FromClient::Resolve(_)
            | FromClient::FlavorsRead(_)
            | FromClient::CreatorsRead(_)
            | FromClient::ReceiptRead(_)
            | FromClient::Subscribe(_) => Self::read(name, None),
            FromClient::SessionRead(ask) => {
                Self::read(name, Some(format!("session:{}", ask.session)))
            }
            FromClient::ViewOpen(ask) => Self::read(name, Some(block(ask.block.block))),
            FromClient::BlockRead(ask) => {
                Self::read(format!("{name} {}", ask.method), Some(target(&ask.to)))
            }
            FromClient::DataRead(ask) => Self::read(name, Some(at(&ask.at))),
            FromClient::DataWrite(ask) => {
                Self::change(name, Some(at(&ask.at))).with(json!({"key": ask.key}))
            }
            FromClient::AskAnswer(ask) => Self::change(name, Some(block(ask.block.block))),
            FromClient::DetachClients(ask) => {
                Self::change(name, ask.session.map(|key| format!("session:{key}")))
            }
            FromClient::LeaseClaim(ask) => Self::lease(ask),
            _ => return None,
        })
    }

    fn lease(ask: &LeaseClaim) -> Self {
        let takes = matches!(ask.claim, Hold::Take);
        let action = if takes { "take" } else { "give" };
        Self::new(Kind::InputLease, action, Some(block(ask.block.block)))
    }

    /// A change of blocks, tabs or sessions.
    pub(super) fn applied(op: &Op, change: &Transition) -> Self {
        let touched = touched(change);
        let named: Vec<_> = touched.iter().take(NAMED).map(String::as_str).collect();
        let target = (!named.is_empty()).then(|| named.join(" "));
        Self::change(format!("APPLY {}", name_of(op)), target)
            .with(json!({"touched": touched.len()}))
    }

    /// A method that changes something: which, and how much came with it, but
    /// not what.
    pub(super) fn call(on: String, method: &str, bytes: usize) -> Self {
        Self::change(method, Some(on)).with(json!({"bytes": bytes}))
    }

    /// A program in a block read the clipboard of the person at a client. `by`
    /// asked for it.
    pub(super) fn clipboard_read(on: BlockKey, bytes: usize, by: Option<&Client>) -> Self {
        let by = by.map(|by| json!({"client": by.id, "name": by.name}));
        Self::new(Kind::ClipboardRead, "read", Some(block(on)))
            .with(json!({"bytes": bytes, "asked_by": by}))
    }

    /// Keep it, as done by `one`.
    pub(super) fn keep(self, one: &Client) {
        if !audit::enabled() {
            return;
        }
        let mut detail = self.more;
        detail["client"] = json!(one.id);
        detail["name"] = json!(one.name);
        let entry = Entry {
            kind: self.kind,
            actor: actor(Some(one)),
            action: self.action,
            target: self.target,
            outcome: Outcome::Allowed,
            detail,
        };
        audit::record_with_client(entry, Some(one.name.clone()), self.only_reads);
    }
}

/// A client came, or is gone. For one from outside `listeners::Visit` says it,
/// also where not every read is written down.
pub(super) fn record_connection(one: &Client, comes: bool) {
    if matches!(one.actor.transport, Transport::Quic | Transport::Wss) {
        return;
    }
    let (kind, action) = if comes {
        (Kind::ConnectionOpen, "open")
    } else {
        (Kind::ConnectionClose, "close")
    };
    Deed {
        only_reads: true,
        ..Deed::new(kind, action, None)
    }
    .keep(one);
}

fn block(key: impl std::fmt::Display) -> String {
    format!("resource:{key}")
}

fn target(to: &Target) -> String {
    match to {
        Target::Block(at) => block(at.block),
        Target::Creator(name) => name.as_str().to_owned(),
        Target::Host => "host".to_owned(),
    }
}

fn at(at: &DataAt) -> String {
    match at {
        DataAt::Host => "host".to_owned(),
        DataAt::Session(key) => format!("session:{key}"),
        DataAt::Tab(key) => format!("tab:{key}"),
        DataAt::Block(key) => block(key),
    }
}

/// The word for it that is sent, such as `session_create`.
fn name_of(op: &Op) -> String {
    let word = match serde_json::to_value(op) {
        Ok(Value::Object(fields)) => fields.into_iter().next().map(|(word, _)| word),
        Ok(Value::String(word)) => Some(word),
        _ => None,
    };
    word.unwrap_or_default()
}

/// Every session, tab and block that a change is about. A session is written
/// anew whenever something in it changes, so it counts only when it is all.
fn touched(change: &Transition) -> Vec<String> {
    let deltas = || change.deltas.iter();
    let about = deltas().filter_map(|delta| match delta {
        Delta::DropSession(key) => Some(format!("session:{key}")),
        Delta::DropTab(key) => Some(format!("tab:{key}")),
        Delta::PutBlock(row) => Some(block(row.key)),
        Delta::DropBlock(key) => Some(block(key)),
        Delta::PutClose(close) => Some(match close.target {
            CloseTarget::Session(key) => format!("session:{key}"),
            CloseTarget::Tab(key) => format!("tab:{key}"),
            CloseTarget::Block(key) => block(key),
        }),
        _ => None,
    });
    let about: Vec<_> = about.collect();
    if !about.is_empty() {
        return about;
    }
    let rows = deltas().filter_map(|delta| match delta {
        Delta::PutSession(row) => Some(format!("session:{}", row.key)),
        Delta::PutTab(row) => Some(format!("tab:{}", row.key)),
        _ => None,
    });
    rows.collect()
}

impl Server {
    /// Keep a record of what `client` did.
    pub(super) fn record(&self, client: u32, deed: Deed) {
        if let Some(one) = self.clients.get(&client) {
            deed.keep(one);
        }
    }

    /// Keep a record of a request that `client` had no right to.
    pub(super) fn record_refused(&self, client: u32, action: &str, no: &No) {
        if no.code != ErrorCode::PermissionDenied || !audit::enabled() {
            return;
        }
        let one = self.clients.get(&client);
        let name = one.map(|one| &one.name);
        let detail = json!({"client": client, "name": name, "reason": no.message});
        let kind = Kind::CommandRefused;
        audit::emit(kind, actor(one), action, None, Outcome::Denied, detail);
    }
}
