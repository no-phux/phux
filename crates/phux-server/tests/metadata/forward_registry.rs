//! The forward registry over the real socket: the bit follows
//! `[forward] tcp`, a server listener's connection crosses as a forward of
//! the listening client, every client lists every listener, any client
//! stops one and its owner hears, and a dropped connection takes its
//! listeners with it.

#![allow(
    clippy::redundant_pub_crate,
    reason = "`unreachable_pub` demands pub(crate) in a test-binary module"
)]

use phux_protocol::caps::ServerFeatureExt2;
use phux_protocol::forward::{ForwardDirection, ForwardListener, ForwardOp, ForwardSpec};
use phux_protocol::wire::frame::{
    AgentEvent, Command, CommandResult, CommandValue, ErrorCode, FrameKind,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};

use phux_server_testkit::{SpawnedServer, assert_command_error, command, recv_until, run_local};

use crate::common::{connect_as, full_caps};

const fn forward(op: ForwardOp) -> Command {
    Command::Forward { op }
}

fn spec(listen_port: u16) -> ForwardSpec {
    ForwardSpec {
        listen_host: "127.0.0.1".to_owned(),
        listen_port,
        host: "localhost".to_owned(),
        port: 3000,
    }
}

fn registry_advertised(hello_ok: &FrameKind) -> bool {
    advertises2(hello_ok, ServerFeatureExt2::ForwardRegistry)
}

fn advertises2(hello_ok: &FrameKind, feature: ServerFeatureExt2) -> bool {
    let FrameKind::HelloOk { server_caps, .. } = hello_ok else {
        panic!("expected HELLO_OK: {hello_ok:?}");
    };
    server_caps.features_ext2.contains(feature)
}

fn listener(result: CommandResult) -> ForwardListener {
    match result {
        CommandResult::OkWith(CommandValue::ForwardListener(listener)) => *listener,
        other => panic!("expected a listener: {other:?}"),
    }
}

async fn list(stream: &mut UnixStream, request_id: u32) -> Vec<ForwardListener> {
    match command(stream, request_id, forward(ForwardOp::List)).await {
        CommandResult::OkWith(CommandValue::ForwardListeners(listeners)) => listeners,
        other => panic!("list: {other:?}"),
    }
}

/// The next forward event this client is sent.
async fn forward_event(stream: &mut UnixStream) -> AgentEvent {
    recv_until(stream, |_, frame| match frame {
        FrameKind::Event {
            event: event @ (AgentEvent::ForwardAccepted { .. } | AgentEvent::ForwardStopped { .. }),
            stamp: None,
            ..
        } => Some(event),
        _ => None,
    })
    .await
}

#[test]
fn a_reverse_forward_crosses_and_every_client_lists_and_stops_it() {
    run_local(async {
        let server = SpawnedServer::start(None, |_| {});
        let (mut owner, hello_ok) = connect_as(&server.socket, "phux-forward", full_caps()).await;
        let (mut other, _) = connect_as(&server.socket, "phux-forward-ls", full_caps()).await;
        assert!(registry_advertised(&hello_ok));
        assert!(advertises2(&hello_ok, ServerFeatureExt2::ForwardUnix));

        let remote =
            listener(command(&mut owner, 1, forward(ForwardOp::Listen { spec: spec(0) })).await);
        assert_eq!(remote.direction, ForwardDirection::Remote);
        let announce = forward(ForwardOp::Announce { spec: spec(8080) });
        let local = listener(command(&mut owner, 2, announce).await);

        // A connection to the server's port becomes a forward of the owner.
        let mut peer = TcpStream::connect(("127.0.0.1", remote.spec.listen_port))
            .await
            .unwrap();
        let AgentEvent::ForwardAccepted {
            listener: from,
            forward: id,
        } = forward_event(&mut owner).await
        else {
            panic!("expected forward_accepted");
        };
        assert_eq!(from, remote.id);
        peer.write_all(b"ping").await.unwrap();
        let read = forward(ForwardOp::Read { id, max_bytes: 64 });
        match command(&mut owner, 3, read).await {
            CommandResult::OkWith(CommandValue::ForwardChunk(chunk)) => {
                assert_eq!(chunk.bytes, b"ping");
            }
            other => panic!("read: {other:?}"),
        }
        let write = forward(ForwardOp::Write {
            id,
            bytes: b"pong".to_vec(),
            fin: false,
        });
        assert_eq!(command(&mut owner, 4, write).await, CommandResult::Ok);
        let mut pong = [0; 4];
        peer.read_exact(&mut pong).await.unwrap();
        assert_eq!(&pong, b"pong");

        // Another client sees both, with their owner, and stops them.
        let listed = list(&mut other, 1).await;
        assert_eq!(
            listed
                .iter()
                .map(|l| (l.id, l.direction))
                .collect::<Vec<_>>(),
            [
                (remote.id, ForwardDirection::Remote),
                (local.id, ForwardDirection::Local)
            ]
        );
        assert!(listed.iter().all(|l| l.client_name == "phux-forward"));
        assert_eq!(listed[0].traffic.map(|t| t.active), Some(1));
        let stop = forward(ForwardOp::Stop { listener: local.id });
        assert_eq!(command(&mut other, 2, stop).await, CommandResult::Ok);
        assert_eq!(
            forward_event(&mut owner).await,
            AgentEvent::ForwardStopped { listener: local.id }
        );
        let again = command(
            &mut other,
            3,
            forward(ForwardOp::Stop { listener: local.id }),
        )
        .await;
        assert_command_error(&again, ErrorCode::NotFound);

        // The owner leaving takes its server listener with it.
        drop(owner);
        let mut end = [0; 1];
        assert_eq!(peer.read(&mut end).await.unwrap(), 0, "its forward ended");
        // Its listeners left the registry before its forwards closed.
        assert!(list(&mut other, 4).await.is_empty());
        // The accept task drops the socket once it runs again.
        let closed = async {
            while TcpStream::connect(("127.0.0.1", remote.spec.listen_port))
                .await
                .is_ok()
            {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), closed)
            .await
            .expect("nothing listens there any more");
        server.stop().await;
    });
}

#[test]
fn tcp_false_hides_the_registry_and_refuses_it() {
    run_local(async {
        let server = SpawnedServer::start(None, |cfg| cfg.forward.tcp = false);
        let (mut stream, hello_ok) = connect_as(&server.socket, "forward-test", full_caps()).await;
        assert!(!registry_advertised(&hello_ok));
        assert!(!advertises2(&hello_ok, ServerFeatureExt2::ForwardUnix));
        for (request_id, op) in [
            (1, ForwardOp::Listen { spec: spec(0) }),
            (2, ForwardOp::Announce { spec: spec(1) }),
            (3, ForwardOp::List),
            (4, ForwardOp::Stop { listener: 1 }),
            (
                5,
                ForwardOp::OpenUnix {
                    path: "/run/app.sock".to_owned(),
                },
            ),
        ] {
            let refused = command(&mut stream, request_id, forward(op)).await;
            assert_command_error(&refused, ErrorCode::Unsupported);
        }
        server.stop().await;
    });
}
