//! The ssh keys of a client's person, for what runs here ([`crate::ssh_agent`]).
//! Whoever asks for the next request offers its agent, until it leaves.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use phux_core::block::{BlockKey, Opaque};
use phux_protocol::v2::host::{SshAsked, ssh_asked_bytes};
use phux_protocol::v2::terminal::{NOTIFY, NOTIFY_BODY, Notify};
use tokio::sync::{Mutex, mpsc};

use super::audited::actor;
use super::host::{Host, Server};
use crate::audit::AuditActor;
use crate::ssh_agent::{self, Broker, Brokers, MAX_PENDING, Offers};

/// How long a client waits for a request before it has to ask again.
const WAITS: Duration = Duration::from_secs(60);

type Inbox = Arc<Mutex<mpsc::Receiver<Bytes>>>;

/// A client that serves its agent, and the requests it has not fetched.
#[derive(Debug)]
pub(super) struct Offer {
    client: u32,
    to: mpsc::Sender<Bytes>,
    inbox: Inbox,
}

impl Offers for Offer {
    type Client = u32;
    type Pane = BlockKey;

    fn client(&self) -> u32 {
        self.client
    }

    fn is_gone(&self) -> bool {
        // It is withdrawn when it leaves.
        false
    }

    fn ask(&self, id: u64, pane: Option<BlockKey>, message: Vec<u8>) -> Result<(), &'static str> {
        let asked = SshAsked {
            id,
            block: pane.map(|block| *block.as_bytes()),
            message: message.into(),
        };
        let sent = self.to.try_send(ssh_asked_bytes(&asked));
        sent.map_err(|_| "the offering client is not keeping up")
    }
}

impl Brokers for Host {
    type Offer = Offer;

    fn broker<R>(&self, step: impl FnOnce(&mut Broker<Offer>) -> R) -> R {
        self.with(|server, _| step(&mut server.keys))
    }

    fn pane_of(&self, pid: i32) -> Option<BlockKey> {
        let caller = self.with(|server, _| server.caller(pid));
        caller.block.map(|of| of.block)
    }

    fn note(&self, pane: &BlockKey, title: &str, body: String) {
        let notify = Notify {
            title: title.to_owned(),
            body: Some(body),
            level: None,
        };
        let Ok(bytes) = serde_json::to_vec(&notify) else {
            return;
        };
        let body = Opaque {
            format: NOTIFY_BODY.into(),
            bytes: bytes.into(),
        };
        self.with(|server, now| {
            // A connection can outlive its block.
            let flavor = server.registry.flavor_of(*pane);
            let Some(spec) = flavor.and_then(|flavor| flavor.event(NOTIFY)) else {
                return;
            };
            let need = spec.need.clone();
            if server.keys.note_due(pane) {
                server.reported(*pane, (NOTIFY, &need), &body, now);
            }
        });
    }

    fn who(&self, client: u32) -> (AuditActor, u64, Option<String>) {
        self.with(|server, _| {
            let one = server.clients.get(&client);
            (actor(one), client.into(), one.map(|one| one.name.clone()))
        })
    }
}

impl Server {
    /// Where the requests for `client` are, which offers its agent with that. One
    /// that has left since it asked offers nothing: nobody would take it back.
    /// Says whether the offer is new.
    fn inbox(&mut self, client: u32) -> Option<(Inbox, bool)> {
        if let Some(offer) = self.keys.offer_of(client) {
            return Some((offer.inbox.clone(), false));
        }
        self.clients.get(&client)?;
        let (to, inbox) = mpsc::channel(MAX_PENDING);
        let inbox = Arc::new(Mutex::new(inbox));
        self.keys.offer(Offer {
            client,
            to,
            inbox: inbox.clone(),
        });
        Some((inbox, true))
    }
}

/// The next request for `client`, or nothing when none comes for a while.
pub(super) async fn next(host: &Host, client: u32) -> Bytes {
    let Some((inbox, is_new)) = host.with(|server, _| server.inbox(client)) else {
        return Bytes::new();
    };
    if is_new {
        ssh_agent::offered(host, client);
    }
    let asked = async { inbox.lock().await.recv().await };
    let asked = tokio::time::timeout(WAITS, asked).await;
    asked.ok().flatten().unwrap_or_default()
}
