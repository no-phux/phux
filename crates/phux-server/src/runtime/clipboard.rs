//! A pane's process reaches the clipboard of the person typing into it
//! (`CLIPBOARD_COPY`, `CLIPBOARD_PASTE`, `CLIPBOARD_REFUSE`, behind
//! `features_ext2.CLIPBOARD`; `phux_protocol::clipboard`).
//!
//! One client hears of a request: the one a link request goes to
//! ([`super::open_url`]), if it offered `CLIPBOARD`. A paste waits in
//! `ServerState`, one per pane, for that client's `CLIPBOARD_REPLY` or
//! `CLIPBOARD_REFUSE`.

use std::collections::HashMap;
use std::time::Duration;

use phux_protocol::clipboard::{CLIPBOARD_SECS, ClipboardOp, ClipboardRefusal};
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::input::paste::ClipboardData;
use phux_protocol::wire::frame::{
    AgentEvent, CommandResult, CommandValue, ErrorCode, FrameKind, MAX_CLIPBOARD_TEXT,
};
use tokio::sync::oneshot;

use super::commands::CommandContext;
use crate::state::{ClientId, Outbound, ServerState, SharedState};

const DEADLINE: Duration = Duration::from_secs(CLIPBOARD_SECS);

type Answer = Result<ClipboardData, ClipboardRefusal>;

/// One paste waiting on `client`'s answer.
#[derive(Debug)]
struct Pending {
    client: ClientId,
    answer: oneshot::Sender<Answer>,
}

/// The server's waiting pastes, by the pane they come from.
#[derive(Debug, Default)]
pub(crate) struct Pastes {
    pending: HashMap<WireResourceId, Pending>,
}

impl Pastes {
    /// `client` left its session: what waits on it ends now.
    pub(crate) fn withdraw(&mut self, client: ClientId) {
        self.pending.retain(|_, waiting| waiting.client != client);
    }

    /// `client`'s `CLIPBOARD_REPLY` for `terminal`: a paste waiting on it
    /// takes the text, otherwise it comes back for the pane.
    pub(crate) fn take_reply(
        &mut self,
        client: ClientId,
        terminal: &WireResourceId,
        text: ClipboardData,
    ) -> Option<ClipboardData> {
        match self.take(client, terminal) {
            Some(waiting) => {
                let _ = waiting.answer.send(Ok(text));
                None
            }
            None => Some(text),
        }
    }

    fn take(&mut self, client: ClientId, terminal: &WireResourceId) -> Option<Pending> {
        let asked = self.pending.get(terminal)?.client == client;
        asked.then(|| self.pending.remove(terminal)).flatten()
    }
}

pub(super) async fn handle(
    ctx: &CommandContext,
    terminal: WireResourceId,
    op: ClipboardOp,
) -> CommandResult {
    match op {
        ClipboardOp::Copy { text } if text.len() > MAX_CLIPBOARD_TEXT => {
            CommandResult::error(ErrorCode::InvalidCommand, "the text is over 1 MiB")
        }
        ClipboardOp::Copy { text } => ctx
            .state
            .with_mut(|s| ask(s, &terminal, Some(text)))
            .map_or_else(nobody, |_| CommandResult::Ok),
        ClipboardOp::Paste => paste(ctx, terminal, DEADLINE).await,
        ClipboardOp::Refuse { reason } => refuse(ctx, &terminal, reason),
    }
}

fn nobody(code: ErrorCode) -> CommandResult {
    let why = if code == ErrorCode::ResourceExhausted {
        "this pane already has a paste waiting"
    } else {
        "no attached client that takes clipboard requests is typing in this pane"
    };
    CommandResult::error(code, why)
}

/// Send `terminal`'s request to the client it goes to: `text` to copy, or
/// `None` to paste.
fn ask(
    s: &ServerState,
    terminal: &WireResourceId,
    text: Option<String>,
) -> Result<ClientId, ErrorCode> {
    let (client, tx) = super::open_url::asks(s, terminal, |caps| caps.clipboard)
        .ok_or(ErrorCode::ClientNotFound)?;
    let event = FrameKind::Event {
        terminal: Some(terminal.clone()),
        event: AgentEvent::Clipboard { text },
        stamp: None,
    };
    tx.try_send(Outbound::Frame(event))
        .map_err(|_| ErrorCode::ClientNotFound)?;
    Ok(client)
}

/// Forgets a paste however its wait ends, the asker's disconnect included.
struct Unwait<'a>(&'a SharedState);

impl Drop for Unwait<'_> {
    fn drop(&mut self) {
        self.0.with_mut(|s| {
            s.clipboard_pastes_mut()
                .pending
                .retain(|_, waiting| !waiting.answer.is_closed());
        });
    }
}

async fn paste(
    ctx: &CommandContext,
    terminal: WireResourceId,
    deadline: Duration,
) -> CommandResult {
    let (answer, answered) = oneshot::channel();
    let asked = ctx.state.with_mut(|s| {
        if s.clipboard_pastes_mut().pending.contains_key(&terminal) {
            return Err(ErrorCode::ResourceExhausted);
        }
        let client = ask(s, &terminal, None)?;
        let waiting = Pending { client, answer };
        s.clipboard_pastes_mut().pending.insert(terminal, waiting);
        Ok(())
    });
    if let Err(code) = asked {
        return nobody(code);
    }
    let _unwait = Unwait(&ctx.state);
    let (code, why) = match tokio::time::timeout(deadline, answered).await {
        Ok(Ok(Ok(text))) => return CommandResult::OkWith(CommandValue::Bytes(text.0.into_bytes())),
        Ok(Ok(Err(ClipboardRefusal::Disabled))) => (
            ErrorCode::PermissionDenied,
            "the attached client's defaults.clipboard-read is deny",
        ),
        Ok(Ok(Err(ClipboardRefusal::Declined))) => {
            (ErrorCode::PermissionDenied, "the person declined")
        }
        Ok(Ok(Err(ClipboardRefusal::Unavailable))) => (
            ErrorCode::Unavailable,
            "the attached client can't read its clipboard for this pane now",
        ),
        Ok(Err(_)) => (ErrorCode::Unavailable, "the person's client left"),
        Err(_) => (
            ErrorCode::Unavailable,
            "the person's client did not answer in time",
        ),
    };
    CommandResult::error(code, why)
}

/// Only the client that was asked refuses, for the pane that asked.
fn refuse(
    ctx: &CommandContext,
    terminal: &WireResourceId,
    reason: ClipboardRefusal,
) -> CommandResult {
    let waiting = ctx
        .state
        .with_mut(|s| s.clipboard_pastes_mut().take(ctx.client_id, terminal));
    let Some(waiting) = waiting else {
        return CommandResult::error(
            ErrorCode::NotFound,
            "no paste from this pane is waiting on this connection",
        );
    };
    let _ = waiting.answer.send(Err(reason));
    CommandResult::Ok
}

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
