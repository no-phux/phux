use std::time::Duration;

use phux_protocol::forward::{ForwardChunk, ForwardDirection, ForwardListener, ForwardSpec};
use phux_protocol::wire::frame::{AgentEvent, CommandResult, CommandValue, ErrorCode, FrameKind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use super::listen;
use crate::runtime::commands::CommandContext;
use crate::runtime::forward::slots::MAX_FORWARDS;
use crate::runtime::forward::{Forwards, close_all, read, registry, write};
use crate::state::{ClientId, Outbound, SharedState};

const IDLE: Duration = Duration::from_millis(50);

/// Run `test` where the listener's accept tasks can be spawned.
async fn local<F: Future<Output = ()>>(test: F) {
    tokio::task::LocalSet::new().run_until(test).await;
}

fn client(state: &SharedState, id: u64) -> (CommandContext, mpsc::Receiver<Outbound>) {
    let (out_tx, out_rx) = mpsc::channel(8);
    (
        CommandContext::for_test(state, ClientId(id), &out_tx),
        out_rx,
    )
}

fn spec(listen_host: &str) -> ForwardSpec {
    ForwardSpec {
        listen_host: listen_host.to_owned(),
        listen_port: 0,
        host: "localhost".to_owned(),
        port: 3000,
    }
}

async fn listening(
    ctx: &CommandContext,
    forwards: &Forwards,
    listen_host: &str,
) -> ForwardListener {
    match listen(ctx, forwards, spec(listen_host)).await {
        CommandResult::OkWith(CommandValue::ForwardListener(listener)) => *listener,
        other => panic!("listen failed: {other:?}"),
    }
}

fn code(result: &CommandResult) -> ErrorCode {
    match result {
        CommandResult::Error { code, .. } => *code,
        other => panic!("expected an error, got {other:?}"),
    }
}

/// The next `forward_accepted`: its listener and forward.
async fn accepted(events: &mut mpsc::Receiver<Outbound>) -> (u64, u64) {
    match events.recv().await {
        Some(Outbound::Frame(FrameKind::Event {
            terminal: None,
            event: AgentEvent::ForwardAccepted { listener, forward },
            stamp: None,
        })) => (listener, forward),
        other => panic!("expected forward_accepted, got {other:?}"),
    }
}

async fn connect(listener: &ForwardListener) -> TcpStream {
    TcpStream::connect(("127.0.0.1", listener.spec.listen_port))
        .await
        .unwrap()
}

async fn read_chunk(ctx: &CommandContext, forwards: &Forwards, id: u64) -> ForwardChunk {
    let lease = forwards.lease_read(id).unwrap();
    match read(ctx, lease, 1024, IDLE).await {
        CommandResult::OkWith(CommandValue::ForwardChunk(chunk)) => chunk,
        other => panic!("read failed: {other:?}"),
    }
}

async fn write_ok(ctx: &CommandContext, forwards: &Forwards, id: u64, bytes: &[u8]) {
    let lease = forwards.lease_write(id).unwrap();
    assert_eq!(write(ctx, lease, bytes, false).await, CommandResult::Ok);
}

fn registered(state: &SharedState) -> Vec<ForwardListener> {
    match registry::list(state) {
        CommandResult::OkWith(CommandValue::ForwardListeners(listeners)) => listeners,
        other => panic!("list failed: {other:?}"),
    }
}

#[tokio::test]
async fn an_accepted_connection_is_a_forward_the_listening_client_pumps() {
    local(async {
        let state = SharedState::new();
        let (ctx, mut events) = client(&state, 1);
        let forwards = Forwards::default();
        let listener = listening(&ctx, &forwards, "127.0.0.1").await;
        assert_eq!(listener.direction, ForwardDirection::Remote);
        assert_eq!(listener.spec.listen_host, "127.0.0.1");
        assert_ne!(
            listener.spec.listen_port, 0,
            "the answer names the bound port"
        );

        let mut peer = connect(&listener).await;
        let (from, id) = accepted(&mut events).await;
        assert_eq!(from, listener.id);
        peer.write_all(b"ping").await.unwrap();
        assert_eq!(read_chunk(&ctx, &forwards, id).await.bytes, b"ping");
        write_ok(&ctx, &forwards, id, b"pong").await;
        let mut pong = [0; 4];
        peer.read_exact(&mut pong).await.unwrap();
        assert_eq!(&pong, b"pong");

        // The listing counts the open connection and what it carried.
        let traffic = registered(&state)[0].traffic.unwrap();
        assert_eq!(
            (traffic.active, traffic.to_target, traffic.from_target),
            (1, 4, 4)
        );
        forwards.close(id);
        assert_eq!(registered(&state)[0].traffic.unwrap().active, 0);
    })
    .await;
}

#[tokio::test]
async fn localhost_listens_on_both_loopback_families_when_it_can() {
    local(async {
        let state = SharedState::new();
        let (ctx, mut events) = client(&state, 1);
        let forwards = Forwards::default();
        let listener = listening(&ctx, &forwards, "localhost").await;
        let _v4 = connect(&listener).await;
        accepted(&mut events).await;
        // Where this host has IPv6 the listener says `localhost` and takes
        // `::1` too; without it, it says what it bound.
        match TcpStream::connect(("::1", listener.spec.listen_port)).await {
            Ok(_v6) => {
                assert_eq!(listener.spec.listen_host, "localhost");
                accepted(&mut events).await;
            }
            Err(_) => assert_eq!(listener.spec.listen_host, "127.0.0.1"),
        }
    })
    .await;
}

#[tokio::test]
async fn a_server_listener_binds_only_loopback_and_needs_a_target() {
    local(async {
        let state = SharedState::new();
        let (ctx, _events) = client(&state, 1);
        let forwards = Forwards::default();
        for host in ["0.0.0.0", "::", "example.com", "10.0.0.5", ""] {
            let refused = listen(&ctx, &forwards, spec(host)).await;
            assert_eq!(code(&refused), ErrorCode::PermissionDenied, "{host:?}");
        }
        let no_target = ForwardSpec {
            port: 0,
            ..spec("127.0.0.1")
        };
        assert_eq!(
            code(&listen(&ctx, &forwards, no_target).await),
            ErrorCode::InvalidCommand
        );
        // A port someone else holds is unavailable, and nothing registers.
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = ForwardSpec {
            listen_port: taken.local_addr().unwrap().port(),
            ..spec("127.0.0.1")
        };
        assert_eq!(
            code(&listen(&ctx, &forwards, busy).await),
            ErrorCode::Unavailable
        );
        assert!(registered(&state).is_empty());
    })
    .await;
}

#[tokio::test]
async fn a_stopped_listener_accepts_nothing_new_and_its_open_forwards_go_on() {
    local(async {
        let state = SharedState::new();
        let (ctx, mut events) = client(&state, 1);
        let (other, _other_events) = client(&state, 2);
        let forwards = Forwards::default();
        let listener = listening(&ctx, &forwards, "127.0.0.1").await;
        let mut peer = connect(&listener).await;
        let (_, id) = accepted(&mut events).await;

        assert_eq!(registry::stop(&other, listener.id), CommandResult::Ok);
        match events.recv().await {
            Some(Outbound::Frame(FrameKind::Event {
                event: AgentEvent::ForwardStopped { listener: stopped },
                ..
            })) => assert_eq!(stopped, listener.id),
            other => panic!("expected forward_stopped, got {other:?}"),
        }
        // The accept task drops its socket once it sees the stop.
        while TcpStream::connect(("127.0.0.1", listener.spec.listen_port))
            .await
            .is_ok()
        {
            tokio::task::yield_now().await;
        }
        peer.write_all(b"still").await.unwrap();
        assert_eq!(read_chunk(&ctx, &forwards, id).await.bytes, b"still");
    })
    .await;
}

#[tokio::test]
async fn a_connection_holding_every_forward_closes_what_it_accepts() {
    local(async {
        let state = SharedState::new();
        let (ctx, mut events) = client(&state, 1);
        let forwards = Forwards::default();
        let held: Vec<_> = (0..MAX_FORWARDS)
            .map(|_| forwards.reserve("held".to_owned()).unwrap())
            .collect();
        let listener = listening(&ctx, &forwards, "127.0.0.1").await;
        let mut peer = connect(&listener).await;
        // Closed at once: the peer reads the end, and the client hears
        // nothing of it.
        assert_eq!(peer.read(&mut [0; 1]).await.unwrap(), 0);
        assert!(events.try_recv().is_err());
        drop(held);
        let _next = connect(&listener).await;
        accepted(&mut events).await;
    })
    .await;
}

#[tokio::test]
async fn an_ending_connection_takes_its_listeners_and_their_sockets_with_it() {
    local(async {
        let state = SharedState::new();
        let (ctx, mut events) = client(&state, 1);
        let forwards = Forwards::default();
        let listener = listening(&ctx, &forwards, "127.0.0.1").await;
        let mut peer = connect(&listener).await;
        accepted(&mut events).await;

        close_all(&state, ClientId(1), &forwards);
        assert!(registered(&state).is_empty());
        assert!(forwards.is_empty());
        assert_eq!(peer.read(&mut [0; 1]).await.unwrap(), 0);
        while TcpStream::connect(("127.0.0.1", listener.spec.listen_port))
            .await
            .is_ok()
        {
            tokio::task::yield_now().await;
        }
    })
    .await;
}

/// A stop while the owner's mailbox is full does not wait on it: the
/// connection waiting to be announced closes, the port is free at once, and
/// the owner still hears of the stop, but never of that connection.
#[tokio::test]
async fn a_stop_with_a_full_mailbox_frees_the_port_and_closes_the_waiting_connection() {
    local(async {
        let state = SharedState::new();
        let (out_tx, mut events) = mpsc::channel(1);
        let ctx = CommandContext::for_test(&state, ClientId(1), &out_tx);
        let (other, _other_events) = client(&state, 2);
        let forwards = Forwards::default();
        let listener = listening(&ctx, &forwards, "127.0.0.1").await;
        out_tx.try_send(Outbound::Frame(FrameKind::Detach)).unwrap();
        let mut peer = connect(&listener).await;
        // The accept task took the connection and now waits for room.
        while forwards.is_empty() {
            tokio::task::yield_now().await;
        }

        assert_eq!(registry::stop(&other, listener.id), CommandResult::Ok);
        assert_eq!(peer.read(&mut [0; 1]).await.unwrap(), 0, "closed, not held");
        assert!(forwards.is_empty());
        let rebound = std::net::TcpListener::bind(("127.0.0.1", listener.spec.listen_port));
        assert!(rebound.is_ok(), "the port is free: {rebound:?}");

        assert!(matches!(
            events.recv().await,
            Some(Outbound::Frame(FrameKind::Detach))
        ));
        match events.recv().await {
            Some(Outbound::Frame(FrameKind::Event {
                event: AgentEvent::ForwardStopped { listener: id },
                ..
            })) => assert_eq!(id, listener.id),
            other => panic!("expected forward_stopped, got {other:?}"),
        }
    })
    .await;
}

/// A server listener never shares its port with another program's
/// listener, a wildcard one included: that would take its loopback traffic.
#[tokio::test]
async fn a_server_listener_never_stacks_on_another_programs_port() {
    local(async {
        let state = SharedState::new();
        let (ctx, _events) = client(&state, 1);
        let forwards = Forwards::default();
        let theirs = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let taken = ForwardSpec {
            listen_port: theirs.local_addr().unwrap().port(),
            ..spec("127.0.0.1")
        };
        assert_eq!(
            code(&listen(&ctx, &forwards, taken).await),
            ErrorCode::Unavailable
        );
    })
    .await;
}

/// A listen still binding when its connection ends registers nothing: the
/// teardown already withdrew the connection's listeners, and a listener
/// for a client that is gone would be listed and counted forever.
#[tokio::test]
async fn a_listen_that_finishes_after_its_connection_ended_registers_nothing() {
    local(async {
        let state = SharedState::new();
        let (ctx, _events) = client(&state, 1);
        let forwards = Forwards::default();
        close_all(&state, ClientId(1), &forwards);
        let late = listen(&ctx, &forwards, spec("127.0.0.1")).await;
        assert_eq!(code(&late), ErrorCode::Unavailable);
        assert!(registered(&state).is_empty());

        // The registry refuses a connection that is going away, too.
        let (ending, _events) = client(&state, 2);
        ending.token.cancel();
        let refused = listen(&ending, &Forwards::default(), spec("127.0.0.1")).await;
        assert_eq!(code(&refused), ErrorCode::Unavailable);
        assert!(registered(&state).is_empty());
    })
    .await;
}
