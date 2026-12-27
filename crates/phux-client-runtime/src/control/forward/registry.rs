//! The listener registry's calls and events (`FORWARD_LISTEN`,
//! `FORWARD_ANNOUNCE`, `FORWARD_LIST`, `FORWARD_STOP`; `forward_accepted`,
//! `forward_stopped`), behind `features_ext2.FORWARD_REGISTRY`.
//!
//! A registration lasts as long as the connection: after a reconnect a
//! client listens or announces again, and gets a new id.

use phux_protocol::forward::{ForwardListener, ForwardOp, ForwardSpec};
use phux_protocol::wire::frame::{AgentEvent, CommandResult, CommandValue, FrameKind};

use super::{ForwardCall, ForwardError, call, done, refused};
use crate::control::{ControlPlane, Event};
use crate::runtime::Client;

impl ControlPlane {
    /// Whether the connected server advertises `FORWARD_REGISTRY`.
    #[must_use]
    pub fn forward_registry_supported(&self) -> bool {
        self.method_advertised("FORWARD_LISTEN")
    }

    /// Tell the server about a listener this client runs, so other clients
    /// list it and can stop it ([`ListenerEvent::Stopped`]).
    pub fn forward_announce(
        &mut self,
        spec: ForwardSpec,
    ) -> Result<ForwardCall<ForwardListener>, ForwardError> {
        self.send_forward(ForwardOp::Announce { spec }, registered)
    }

    /// Every listener on the server, from every client, in id order.
    pub fn forward_list(&mut self) -> Result<ForwardCall<Vec<ForwardListener>>, ForwardError> {
        self.send_forward(ForwardOp::List, listed)
    }

    /// Stop listener `listener`, whichever client holds it.
    pub fn forward_stop(&mut self, listener: u64) -> Result<ForwardCall<()>, ForwardError> {
        self.send_forward(ForwardOp::Stop { listener }, done)
    }
}

/// A `FORWARD_ANNOUNCE` call answered through `answer`, for tests that play
/// the server.
#[cfg(test)]
pub(crate) const fn announce_call(
    answer: tokio::sync::oneshot::Receiver<CommandResult>,
) -> ForwardCall<ForwardListener> {
    ForwardCall {
        answer,
        decode: registered,
    }
}

fn registered(result: CommandResult) -> Result<ForwardListener, ForwardError> {
    match result {
        CommandResult::OkWith(CommandValue::ForwardListener(listener)) => Ok(*listener),
        other => Err(refused(other)),
    }
}

fn listed(result: CommandResult) -> Result<Vec<ForwardListener>, ForwardError> {
    match result {
        CommandResult::OkWith(CommandValue::ForwardListeners(listeners)) => Ok(listeners),
        other => Err(refused(other)),
    }
}

/// The listener of this client's that `event` says another client stopped.
#[must_use]
pub fn stopped_listener(event: &Event) -> Option<u64> {
    let Event::Frame(frame) = event else {
        return None;
    };
    match **frame {
        FrameKind::Event {
            event: AgentEvent::ForwardStopped { listener },
            ..
        } => Some(listener),
        _ => None,
    }
}

/// Register a listener this client runs ([`ControlPlane::forward_announce`]).
pub async fn announce(client: &Client, spec: ForwardSpec) -> Result<ForwardListener, ForwardError> {
    call(client, |control| control.forward_announce(spec)).await
}

/// Every listener on the server behind `client`.
///
/// What the server reports here is for showing and stopping only: its
/// targets are other clients' and the server's own words, so never dial
/// one ([`super::LocalTarget`] is built from this client's own spec).
pub async fn list(client: &Client) -> Result<Vec<ForwardListener>, ForwardError> {
    call(client, ControlPlane::forward_list).await
}

/// Stop listener `listener` on the server behind `client`.
pub async fn stop(client: &Client, listener: u64) -> Result<(), ForwardError> {
    call(client, |control| control.forward_stop(listener)).await
}
