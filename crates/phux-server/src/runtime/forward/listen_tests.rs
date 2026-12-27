use crate::test_support::block_on_local;
use std::time::Duration;

use phux_protocol::forward::{ForwardChunk, ForwardDirection, ForwardListener, ForwardSpec};
use phux_protocol::wire::frame::{AgentEvent, CommandResult, CommandValue, ErrorCode, FrameKind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use crate::runtime::forward::registry;
use crate::state::ClientId;

const IDLE: Duration = Duration::from_millis(50);

fn spec(listen_host: &str) -> ForwardSpec {
    ForwardSpec {
        listen_host: listen_host.to_owned(),
        listen_port: 0,
        host: "localhost".to_owned(),
        port: 3000,
    }
}

async fn connect(listener: &ForwardListener) -> TcpStream {
    TcpStream::connect(("127.0.0.1", listener.spec.listen_port))
        .await
        .unwrap()
}
