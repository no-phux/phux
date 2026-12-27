use std::net::SocketAddr;
use std::time::Duration;

use phux_protocol::forward::{ForwardChunk, MAX_FORWARD_CHUNK_BYTES};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

use super::{Target, connect, target};
use crate::state::ClientId;

const IDLE: Duration = Duration::from_millis(50);
const CHUNK: u32 = 256 * 1024;

async fn listener() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

/// A target that echoes until its peer finishes, then finishes too.
async fn echo() -> u16 {
    let (listener, port) = listener().await;
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut rd, mut wr) = stream.split();
                let _ = tokio::io::copy(&mut rd, &mut wr).await;
            });
        }
    });
    port
}

fn message(result: CommandResult) -> String {
    match result {
        CommandResult::Error { message, .. } => message,
        other => panic!("expected an error, got {other:?}"),
    }
}
