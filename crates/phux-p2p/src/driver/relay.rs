//! The way to the relays: one task for each WebSocket.

use std::sync::Arc;

use futures_util::{SinkExt as _, StreamExt as _};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use super::Driver;
use crate::ffi::Refused;
use crate::{Network, Relay};

/// `BP_EP_RELAY_AUTHED` and `BP_EP_RELAY_FATAL`.
const AUTHED: u8 = 2;
const FATAL: u8 = 4;

/// What a relay's task has to say.
pub(super) enum Heard {
    Open,
    Message(Message),
    Closed { code: u16, reason: String },
}

impl Driver {
    pub(super) fn relay_status(&self, state: u8, error: u8, url: &str) {
        tracing::debug!(state, error, url, "a relay");
        self.status.send_replace(match state {
            AUTHED => Relay::Ready(url.to_owned()),
            FATAL => Relay::Refused(url.to_owned()),
            _ => Relay::Away,
        });
    }

    pub(super) fn dial_relay(&mut self, relay: u32, url: &str) {
        let (to, sends) = mpsc::unbounded_channel();
        self.relays.insert(relay, to);
        let network = Arc::clone(&self.config.network);
        tokio::spawn(relay_task(
            network,
            url.to_owned(),
            relay,
            sends,
            self.heard.clone(),
        ));
    }

    pub(super) fn to_relay(&self, relay: u32, message: Message) {
        if let Some(to) = self.relays.get(&relay) {
            let _ = to.send(message);
        }
    }

    pub(super) fn heard(&mut self, relay: u32, heard: Heard) -> Result<(), Refused> {
        let now = self.now();
        match heard {
            Heard::Open => self.core.on_relay_open(relay, now),
            Heard::Message(Message::Text(text)) => {
                self.core.on_relay_text(relay, text.as_bytes(), now)
            }
            Heard::Message(Message::Binary(data)) => self.core.on_relay_bytes(relay, &data, now),
            Heard::Message(_) => Ok(()),
            Heard::Closed { code, reason } => {
                self.relays.remove(&relay);
                self.core.on_relay_closed(relay, code, &reason, now)
            }
        }
    }
}

async fn relay_task(
    network: Arc<dyn Network>,
    url: String,
    relay: u32,
    mut sends: mpsc::UnboundedReceiver<Message>,
    heard: mpsc::Sender<(u32, Heard)>,
) {
    let closed = |code, reason: String| Heard::Closed { code, reason };
    let socket = match network.relay(&url).await {
        Ok(socket) => socket,
        Err(error) => {
            tracing::debug!(%error, url, "a relay was not reached");
            let _ = heard.send((relay, closed(1006, String::new()))).await;
            return;
        }
    };
    if heard.send((relay, Heard::Open)).await.is_err() {
        return;
    }
    let (mut to, mut from) = socket.split();
    let last = loop {
        tokio::select! {
            message = sends.recv() => {
                let Some(message) = message else {
                    let _ = to.close().await;
                    return;
                };
                if let Err(error) = to.send(message).await {
                    break closed(1006, error.to_string());
                }
            }
            message = from.next() => match message {
                Some(Ok(Message::Close(frame))) => break frame.map_or_else(
                    || closed(1005, String::new()),
                    |frame| closed(frame.code.into(), frame.reason.to_string()),
                ),
                Some(Ok(message)) => {
                    if heard.send((relay, Heard::Message(message))).await.is_err() {
                        return;
                    }
                }
                Some(Err(error)) => break closed(1006, error.to_string()),
                None => break closed(1006, String::new()),
            },
        }
    };
    let _ = heard.send((relay, last)).await;
}
