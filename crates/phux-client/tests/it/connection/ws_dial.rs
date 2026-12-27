use bytes::BytesMut;
use futures_util::{SinkExt, StreamExt};
use phux_protocol::PROTOCOL_VERSION;
use phux_protocol::caps::{BootstrapCapabilities, ServerCapabilities, select_bootstrap_profile};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::FrameKind;
use tokio_tungstenite::tungstenite::Message;
