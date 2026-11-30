//! The server's registry of forwards' listeners (`FORWARD_LISTEN`,
//! `FORWARD_ANNOUNCE`, `FORWARD_LIST`, `FORWARD_STOP`, behind
//! `features_ext2.FORWARD_REGISTRY`; `docs/ssh.md#forwarding-a-port`).
//!
//! It lives in `ServerState`, so every connection lists and stops the same
//! listeners in one lock. A server listener (`-R`) is registered with the
//! token that stops its accept tasks and the [`Traffic`] its forwards count
//! into; a client's own listener (`-L`) is only a record. Ids are never
//! reused within a server process.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use phux_protocol::forward::{
    ForwardDirection, ForwardListener, ForwardSpec, MAX_FORWARD_CLIENT_NAME_BYTES,
    MAX_FORWARD_LISTENERS, MAX_FORWARD_LISTENERS_PER_CONNECTION,
};
use phux_protocol::wire::frame::{AgentEvent, CommandResult, CommandValue, ErrorCode, FrameKind};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::slots::Traffic;
use crate::runtime::commands::CommandContext;
use crate::state::{ClientId, Outbound, SharedState};

/// What only a server listener has.
#[derive(Debug)]
pub(super) struct Serving {
    /// Cancelling it ends the listener's accept tasks, and so its sockets.
    pub(super) stop: CancellationToken,
    pub(super) traffic: Arc<Traffic>,
}

#[derive(Debug)]
struct Entry {
    client: ClientId,
    direction: ForwardDirection,
    spec: ForwardSpec,
    since_ms: u64,
    /// The owner's mailbox, for `forward_stopped`.
    out_tx: mpsc::Sender<Outbound>,
    /// The owner's connection: a `forward_stopped` waits for room in its
    /// mailbox until it ends.
    token: CancellationToken,
    /// `Some` exactly for a server listener.
    serving: Option<Serving>,
}

impl Entry {
    fn view(&self, id: u64, client_name: &str) -> ForwardListener {
        ForwardListener {
            id,
            direction: self.direction,
            client_id: self.client.0,
            client_name: shorten(client_name, MAX_FORWARD_CLIENT_NAME_BYTES).to_owned(),
            spec: self.spec.clone(),
            since_ms: self.since_ms,
            traffic: self
                .serving
                .as_ref()
                .map(|serving| serving.traffic.snapshot()),
        }
    }

    /// Leave the registry: a server listener stops accepting.
    fn end(self, id: u64) -> Ended {
        if let Some(serving) = &self.serving {
            serving.stop.cancel();
        }
        Ended {
            id,
            owner: self.client,
            direction: self.direction,
            spec: self.spec,
        }
    }
}

/// A listener that left the registry, for its `forward.stop` audit record.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Ended {
    pub(super) id: u64,
    pub(super) owner: ClientId,
    pub(super) direction: ForwardDirection,
    pub(super) spec: ForwardSpec,
}

/// Every registered listener on this server.
#[derive(Debug, Default)]
pub(crate) struct Registry {
    listeners: BTreeMap<u64, Entry>,
    last_id: u64,
    /// The `forward_stopped` notices each owner is still owed, oldest
    /// first, while its one delivery task waits for room in its mailbox.
    owed: HashMap<ClientId, VecDeque<u64>>,
}

impl Registry {
    /// Whether `client` may register one more listener.
    pub(super) fn admit(&self, client: ClientId) -> Result<(), CommandResult> {
        let held = self
            .listeners
            .values()
            .filter(|entry| entry.client == client)
            .count();
        if held >= MAX_FORWARD_LISTENERS_PER_CONNECTION {
            return Err(exhausted(format!(
                "this connection already holds {MAX_FORWARD_LISTENERS_PER_CONNECTION} \
                 forward listeners; stop one"
            )));
        }
        if self.listeners.len() >= MAX_FORWARD_LISTENERS {
            return Err(exhausted(format!(
                "this server already holds {MAX_FORWARD_LISTENERS} forward listeners"
            )));
        }
        Ok(())
    }

    /// Register a listener for `ctx`'s connection, whose `HELLO` name is
    /// `name`, answered as `FORWARD_LIST` shows it; refused over either
    /// bound.
    fn register(
        &mut self,
        ctx: &CommandContext,
        name: &str,
        direction: ForwardDirection,
        spec: ForwardSpec,
        serving: Option<Serving>,
    ) -> Result<ForwardListener, CommandResult> {
        // A connection that is going away holds nothing new.
        if ctx.token.is_cancelled() {
            return Err(super::slots::connection_ended());
        }
        self.admit(ctx.client_id)?;
        self.last_id += 1;
        let entry = Entry {
            client: ctx.client_id,
            direction,
            spec,
            since_ms: unix_ms(),
            out_tx: ctx.out_tx.clone(),
            token: ctx.token.clone(),
            serving,
        };
        let listener = entry.view(self.last_id, name);
        self.listeners.insert(self.last_id, entry);
        Ok(listener)
    }

    /// Every listener, in id order; `name` gives each owner's `HELLO` name.
    fn list(&self, name: impl Fn(ClientId) -> String) -> Vec<ForwardListener> {
        self.listeners
            .iter()
            .map(|(id, entry)| entry.view(*id, &name(entry.client)))
            .collect()
    }

    /// End listener `id`; `None` when there is none. The owner is told by
    /// the [`Notice`] returned.
    fn stop(&mut self, id: u64) -> Option<(Ended, Notice)> {
        let entry = self.listeners.remove(&id)?;
        let notice = Notice {
            owner: entry.client,
            listener: id,
            out_tx: entry.out_tx.clone(),
            token: entry.token.clone(),
        };
        Some((entry.end(id), notice))
    }

    /// `client`'s connection ended: every listener it registered goes,
    /// without an event.
    fn withdraw(&mut self, client: ClientId) -> Vec<Ended> {
        self.owed.remove(&client);
        self.listeners
            .extract_if(.., |_, entry| entry.client == client)
            .map(|(id, entry)| entry.end(id))
            .collect()
    }
}

/// A `forward_stopped` owed to a listener's owner.
#[derive(Debug)]
pub(super) struct Notice {
    owner: ClientId,
    listener: u64,
    out_tx: mpsc::Sender<Outbound>,
    token: CancellationToken,
}

impl Notice {
    /// Owe it to its owner. An owner has one delivery task at a time, which
    /// sends what it is owed in order, each waiting for room in the owner's
    /// mailbox, so a lagging owner still learns its listeners ended; it
    /// gives up when the owner's connection ends, which takes every listener
    /// with it anyway. What is owed is bounded by the owner's listeners.
    fn deliver(self, state: &SharedState) {
        if self.token.is_cancelled() {
            return;
        }
        let first = state.with_mut(|s| {
            let owed = s.forward_registry_mut().owed.entry(self.owner).or_default();
            owed.push_back(self.listener);
            owed.len() == 1
        });
        if !first {
            return;
        }
        let state = state.clone();
        tokio::task::spawn_local(async move {
            let mut next = Some(self.listener);
            while let Some(listener) = next {
                let stopped = Outbound::Frame(FrameKind::Event {
                    terminal: None,
                    event: AgentEvent::ForwardStopped { listener },
                    stamp: None,
                });
                tokio::select! {
                    biased;
                    () = self.token.cancelled() => return,
                    _ = self.out_tx.send(stopped) => {}
                }
                next = state.with_mut(|s| {
                    let owed = &mut s.forward_registry_mut().owed;
                    let queue = owed.get_mut(&self.owner)?;
                    queue.pop_front();
                    let next = queue.front().copied();
                    if next.is_none() {
                        owed.remove(&self.owner);
                    }
                    next
                });
            }
        });
    }
}

fn exhausted(message: String) -> CommandResult {
    CommandResult::error(ErrorCode::ResourceExhausted, message)
}

/// `client`'s `HELLO` name, or empty.
fn client_name(s: &crate::state::ServerState, client: ClientId) -> String {
    s.client_name(client).unwrap_or_default().to_owned()
}

/// The longest prefix of `text` within `max` bytes, on a character boundary.
fn shorten(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Register `spec` for `ctx`'s connection (`action` names the command in
/// the audit log) and answer with it as listed.
pub(super) fn register(
    ctx: &CommandContext,
    action: &str,
    direction: ForwardDirection,
    spec: ForwardSpec,
    serving: Option<Serving>,
) -> Result<ForwardListener, CommandResult> {
    let registered = ctx.state.with_mut(|s| {
        let name = client_name(s, ctx.client_id);
        s.forward_registry_mut()
            .register(ctx, &name, direction, spec, serving)
    })?;
    audit(
        &ctx.state,
        ctx.client_id,
        (crate::audit::Kind::ForwardListen, action),
        &registered.spec,
        serde_json::json!({
            "client": ctx.client_id.0,
            "listener": registered.id,
            "direction": registered.direction.name(),
        }),
    );
    Ok(registered)
}

/// `FORWARD_ANNOUNCE`: record a listener the client runs itself.
pub(super) fn announce(ctx: &CommandContext, spec: ForwardSpec) -> CommandResult {
    if spec.listen_host.is_empty() || !spec.names_a_target() {
        return CommandResult::error(
            ErrorCode::InvalidCommand,
            "an announced forward names where it listens, and a target host and port or Unix socket path",
        );
    }
    match register(ctx, "FORWARD_ANNOUNCE", ForwardDirection::Local, spec, None) {
        Ok(listener) => CommandResult::OkWith(CommandValue::ForwardListener(Box::new(listener))),
        Err(refused) => refused,
    }
}

/// `FORWARD_LIST`: every listener on this server.
pub(super) fn list(state: &SharedState) -> CommandResult {
    let listeners = state.with(|s| s.forward_registry().list(|client| client_name(s, client)));
    CommandResult::OkWith(CommandValue::ForwardListeners(listeners))
}

/// `FORWARD_STOP`, from any connection.
pub(super) fn stop(ctx: &CommandContext, id: u64) -> CommandResult {
    let Some((ended, notice)) = ctx.state.with_mut(|s| s.forward_registry_mut().stop(id)) else {
        return CommandResult::error(ErrorCode::NotFound, format!("no forward listener {id}"));
    };
    notice.deliver(&ctx.state);
    audit_ended(&ctx.state, ctx.client_id, &ended, "stopped");
    CommandResult::Ok
}

/// `client`'s connection ended.
pub(super) fn withdraw(state: &SharedState, client: ClientId) {
    let ended = state.with_mut(|s| s.forward_registry_mut().withdraw(client));
    for ended in &ended {
        audit_ended(state, client, ended, "disconnected");
    }
}

/// `forward.stop`: `by` ended `ended` (its owner, when it disconnected).
fn audit_ended(state: &SharedState, by: ClientId, ended: &Ended, reason: &str) {
    audit(
        state,
        by,
        (crate::audit::Kind::ForwardStop, "FORWARD_STOP"),
        &ended.spec,
        serde_json::json!({
            "client": by.0,
            "owner": ended.owner.0,
            "listener": ended.id,
            "direction": ended.direction.name(),
            "reason": reason,
        }),
    );
}

/// One registry audit record of `kind`, for command `action`, targeting
/// `listen_host:listen_port`.
fn audit(
    state: &SharedState,
    client: ClientId,
    (kind, action): (crate::audit::Kind, &str),
    spec: &ForwardSpec,
    detail: serde_json::Value,
) {
    if !crate::audit::enabled() {
        return;
    }
    let actor = state.with(|s| s.audit_actor(client));
    crate::audit::emit(
        kind,
        actor,
        action,
        Some(super::literal(&spec.listen_host, spec.listen_port)),
        crate::audit::Outcome::Allowed,
        detail,
    );
}

/// How many owners are owed a notice now.
#[cfg(test)]
pub(super) fn owed_owners(state: &SharedState) -> usize {
    state.with(|s| s.forward_registry().owed.len())
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
