use bytes::BytesMut;
use futures_util::{SinkExt, StreamExt};
use phux_client::attach::connection::{Connection, Dial};
use phux_client::attach::{WsDial};
use phux_protocol::PROTOCOL_VERSION;
use phux_protocol::caps::{BootstrapCapabilities, ServerCapabilities, select_bootstrap_profile};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::FrameKind;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::Request;

const TOKEN_HEX: &str = "1111111111111111111111111111111111111111111111111111111111111111";

async fn read_ws_frame<S>(ws: &mut tokio_tungstenite::WebSocketStream<S>) -> FrameKind
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    match ws.next().await.unwrap().unwrap() {
        Message::Binary(data) => FrameKind::decode(&data).unwrap().0,
        other => panic!("expected binary frame, got {other:?}"),
    }
}

async fn write_ws_frame<S>(ws: &mut tokio_tungstenite::WebSocketStream<S>, frame: &FrameKind)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut out = BytesMut::new();
    frame.encode(&mut out);
    ws.send(Message::Binary(out.to_vec().into())).await.unwrap();
}

async fn accept_hello<S>(ws: &mut tokio_tungstenite::WebSocketStream<S>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let FrameKind::Hello { client_caps, .. } = read_ws_frame(ws).await else {
        panic!("expected HELLO");
    };
    let (selected_profile, bootstrap_limits) =
        select_bootstrap_profile(&client_caps, &BootstrapCapabilities::new())
            .expect("fixture profiles intersect");
    write_ws_frame(
        ws,
        &FrameKind::HelloOk {
            protocol_major: PROTOCOL_VERSION.major,
            protocol_minor: PROTOCOL_VERSION.minor,
            protocol_patch: PROTOCOL_VERSION.patch,
            server_caps: ServerCapabilities::new(),
            server_id: Vec::new(),
            selected_profile: Some(selected_profile),
            bootstrap_limits,
        },
    )
    .await;
}

const fn ack(seq: u64) -> FrameKind {
    FrameKind::FrameAck {
        terminal_id: ResourceId::Local { id: 1 },
        stream_id: phux_protocol::StreamId::new(1).expect("stream"),
        bootstrap_id: phux_protocol::BootstrapId::new(1).expect("bootstrap"),
        seq,
    }
}
