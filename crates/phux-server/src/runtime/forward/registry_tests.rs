use crate::test_support::block_on_local;
use phux_protocol::forward::{
    ForwardDirection, ForwardListener, ForwardSpec, MAX_FORWARD_CLIENT_NAME_BYTES,
    MAX_FORWARD_LISTENERS_PER_CONNECTION,
};
use phux_protocol::wire::frame::{AgentEvent, CommandResult, CommandValue, ErrorCode, FrameKind};
use tokio::sync::mpsc;

use super::shorten;
use crate::state::ClientId;

fn spec(listen_port: u16) -> ForwardSpec {
    ForwardSpec {
        listen_host: "127.0.0.1".to_owned(),
        listen_port,
        host: "localhost".to_owned(),
        port: 3000,
    }
}
