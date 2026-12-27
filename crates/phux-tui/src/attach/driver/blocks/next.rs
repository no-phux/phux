//! What an attach waits for.

use std::io;

use phux_client::attach::input::StdinParser;
use phux_client::blocks::LinkError;
use phux_protocol::v2::server::ToClient;
use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::time::Instant;

use super::away::Back;
use super::sessions::Way;
use crate::attach::driver::keyboard;

/// What happened next.
pub(super) enum Next {
    Heard(Result<ToClient, LinkError>),
    Typed(usize),
    Escape,
    Resized,
    Told,
    Draw,
    Back(Back),
    Went(Way),
    /// A new block was waited for long enough.
    Late,
    /// The bar is to be looked at.
    Tick,
    /// The prefix was pressed and nothing after it.
    Popup,
}

/// What the system tells this process.
pub(super) struct Signals {
    winch: Signal,
    hup: Signal,
    term: Signal,
}

impl Signals {
    pub(super) fn listen() -> io::Result<Self> {
        Ok(Self {
            winch: signal(SignalKind::window_change())?,
            hup: signal(SignalKind::hangup())?,
            term: signal(SignalKind::terminate())?,
        })
    }

    pub(super) async fn next(&mut self) -> Next {
        tokio::select! {
            _ = self.winch.recv() => Next::Resized,
            _ = self.hup.recv() => Next::Told,
            _ = self.term.recv() => Next::Told,
        }
    }
}

/// What the person types, on its way from bytes to keys.
pub(super) struct Typing {
    pub(super) parser: StdinParser,
    pub(super) bytes: [u8; 8192],
    /// When what looks like the start of a sequence was only an Escape.
    pub(super) escape: Option<Instant>,
}

impl Typing {
    pub(super) fn new() -> Self {
        Self {
            parser: keyboard::parser().asked_kitty(),
            bytes: [0; 8192],
            escape: None,
        }
    }
}

/// Until then, if there is a then.
pub(super) async fn at(when: Option<Instant>) {
    match when {
        Some(when) => tokio::time::sleep_until(when).await,
        None => std::future::pending().await,
    }
}
