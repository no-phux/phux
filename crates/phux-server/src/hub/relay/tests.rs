//! Relay session tests: shared helpers; each file covers one responsibility.

use phux_protocol::wire::frame::{AgentEvent, CommandValue, StateScope};

use super::*;

pub(super) fn host() -> SatelliteHost {
    SatelliteHost::new("devbox")
}

pub(super) fn decode(bytes: &[u8]) -> FrameKind {
    FrameKind::decode(bytes).expect("frame").0
}

pub(super) fn encode(frame: &FrameKind) -> Vec<u8> {
    let mut buf = BytesMut::new();
    frame.encode(&mut buf);
    buf.to_vec()
}

/// A raw-VT session with a satellite that negotiated `features`.
pub(super) fn negotiated(features: &[ServerFeature]) -> RelaySession {
    RelaySession::new_negotiated(
        host(),
        BootstrapLimits::default(),
        BootstrapProfile::SynthesizedVtRaw,
        ServerFeatureSet::with(features),
    )
}

pub(super) fn agent_event(terminal: u32) -> FrameKind {
    FrameKind::Event {
        terminal: Some(ResourceId::local(terminal)),
        event: AgentEvent::CommandStarted,
        stamp: None,
    }
}

/// Keep both routes open: journaled events should reach the registry, not the proxy.
fn event_receivers(
    session: &mut RelaySession,
    journal: &crate::state::SharedState,
    consumer: ClientId,
    terminals: &[u32],
    capacity: usize,
) -> (mpsc::Receiver<Outbound>, mpsc::Receiver<Outbound>) {
    session.set_journal(Some(journal.clone()));
    let (registry, events) = mpsc::channel(capacity);
    let (proxy, direct) = mpsc::channel(8);
    for &terminal in terminals {
        journal.with_mut(|s| {
            s.subscribe_satellite_events(
                consumer,
                ResourceId::satellite(host(), terminal),
                crate::state::EventFilter::all(),
                None,
                registry.clone(),
            );
        });
        subscribe(session, terminal, consumer, proxy.clone());
    }
    (events, direct)
}

/// The next frame a consumer was sent.
pub(super) fn next_frame(rx: &mut mpsc::Receiver<Outbound>, what: &str) -> FrameKind {
    match rx.try_recv().expect(what) {
        Outbound::Frame(frame) => frame,
        Outbound::FatalError { .. } => panic!("unexpected terminal outbound sentinel"),
    }
}

/// An events-shaped subscription at token 1, with no bootstrap selection.
pub(super) fn proxy(
    terminal: u32,
    client: ClientId,
    out_tx: mpsc::Sender<Outbound>,
) -> ProxySubscription {
    ProxySubscription {
        resource_kind: None,
        terminal,
        client,
        out_tx,
        consumer_cancel: CancellationToken::new(),
        seq: 1,
        awaits_snapshot: false,
        bootstrap_profile: None,
        bootstrap_limits: None,
    }
}

/// Send an unsubscribed `command`: its wire bytes and reply.
pub(super) fn send_command(
    session: &mut RelaySession,
    command: Command,
) -> (Option<Vec<u8>>, oneshot::Receiver<CommandResult>) {
    let (reply, rx) = oneshot::channel();
    let wire = session.handle_request_checked(RelayRequest::Command {
        command,
        reply,
        subscribe: None,
    });
    (wire, rx)
}

impl RelaySession {
    /// Feed one valid satellite frame.
    pub(super) fn feed(&mut self, frame: &FrameKind) {
        self.handle_inbound(&encode(frame))
            .expect("valid satellite frame");
    }

    /// A receipt-less `Unsubscribe::Terminal`.
    pub(super) fn unsubscribe_terminal(
        &mut self,
        client: ClientId,
        terminal: u32,
        seq: u64,
    ) -> Vec<Vec<u8>> {
        self.handle_unsubscribe(Unsubscribe::Terminal {
            client,
            terminal,
            seq,
            reply: None,
        })
    }
}

/// Register a `SUBSCRIBE_EVENTS`-shaped subscription at token 1.
pub(super) fn subscribe(
    session: &mut RelaySession,
    terminal: u32,
    client: ClientId,
    out_tx: mpsc::Sender<Outbound>,
) {
    subscribe_at(session, terminal, client, 1, out_tx);
}

/// [`subscribe`] with an explicit issue-order token.
pub(super) fn subscribe_at(
    session: &mut RelaySession,
    terminal: u32,
    client: ClientId,
    seq: u64,
    out_tx: mpsc::Sender<Outbound>,
) {
    let wire = session.handle_request(RelayRequest::Subscribe {
        subscription: ProxySubscription {
            seq,
            ..proxy(terminal, client, out_tx)
        },
        forward: FrameKind::SubscribeEvents {
            terminal: Some(ResourceId::local(terminal)),
            after_seq: None,
        },
    });
    assert!(
        !wire.is_empty(),
        "atomic subscribe must produce the forward frame"
    );
}

/// Register an `ATTACH_RESOURCE` subscription (starts gated).
pub(super) fn attach(
    session: &mut RelaySession,
    terminal: u32,
    client: ClientId,
    out_tx: mpsc::Sender<Outbound>,
) {
    let selected_profile = session.bootstrap_profile;
    let selected_limits = session.bootstrap_limits;
    let (reply, _rx) = oneshot::channel();
    let wire = session.handle_request(RelayRequest::Command {
        command: Command::attach_terminal(ResourceId::local(terminal), None),
        reply,
        subscribe: Some(ProxySubscription {
            awaits_snapshot: true,
            bootstrap_profile: Some(selected_profile),
            bootstrap_limits: Some(selected_limits),
            ..proxy(terminal, client, out_tx)
        }),
    });
    assert!(!wire.is_empty(), "attach must produce the COMMAND frame");
}

mod archived;
mod bootstrap;
mod capabilities;
mod commands;
mod delivery;
mod events;
mod kind_profiles;
mod kinds;
mod leases;
mod listings;
mod mirror;
mod requests;
mod resume;
mod retention;
mod routing;
mod snapshots;
mod stream;
mod supersede;
mod withdrawal;

use bootstrap::*;
use capabilities::*;
use requests::*;
use snapshots::*;
use supersede::*;
