//! A client whose connection drops redials and asks, by the old
//! connection's `TYPED_STREAM` token, how many typed frames arrived. The
//! count is exact and final: a frame of the old connection that lands after
//! it is dropped, so a resend from the count can't write anything twice.

use phux_protocol::caps::{ClientCapabilities, ColorSupport, LayerSet};
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::wire::frame::{FrameKind, TYPE_ATTACHED, TYPE_RESOURCE_OUTPUT};
use phux_server::LaunchCommand as CommandBuilder;
use phux_server_testkit::screen::Screen;
use phux_server_testkit::{
    SpawnedServer, WIRE_RECV_TIMEOUT, ascii_key, attach_by_name, connect_as, recv_typed,
    recv_typed_before, recv_until, run_local, send_frame,
};
use tokio::net::UnixStream;

const fn caps() -> ClientCapabilities {
    ClientCapabilities::new()
        .with_color_support(ColorSupport::TrueColor)
        .with_layers(LayerSet::all())
}

const fn typed_caps(hello_ok: &FrameKind) -> (Option<[u8; 16]>, Option<u64>) {
    match hello_ok {
        FrameKind::HelloOk { server_caps, .. } => {
            (server_caps.typed_stream, server_caps.typed_resumed)
        }
        _ => (None, None),
    }
}

async fn key(stream: &mut UnixStream, terminal_id: &phux_protocol::ResourceId, c: char) {
    let physical = match c {
        'a' => PhysicalKey::A,
        'b' => PhysicalKey::B,
        'c' => PhysicalKey::C,
        _ => PhysicalKey::D,
    };
    let event = ascii_key(c, physical);
    let terminal_id = terminal_id.clone();
    send_frame(stream, &FrameKind::InputKey { terminal_id, event }).await;
}

/// `PING`, then wait for its `PONG`: every frame before it was dispatched.
/// The pane's output on the way lands on `screen`.
async fn round_trip(stream: &mut UnixStream, nonce: u64, screen: &mut Screen) {
    send_frame(stream, &FrameKind::Ping { nonce }).await;
    recv_until(stream, |_, frame| match frame {
        FrameKind::Pong { nonce: answered } if answered == nonce => Some(()),
        FrameKind::ResourceOutput { bytes, .. } => {
            screen.write(&bytes);
            None
        }
        _ => None,
    })
    .await;
}

/// The pane's first row once it shows `needle`, or what it showed by then.
async fn row0_until(stream: &mut UnixStream, needle: &str, screen: &mut Screen) -> String {
    let deadline = tokio::time::Instant::now() + WIRE_RECV_TIMEOUT;
    while !screen.row(0).contains(needle) {
        let Some((type_byte, frame)) = recv_typed_before(stream, deadline).await else {
            break;
        };
        if let (TYPE_RESOURCE_OUTPUT, FrameKind::ResourceOutput { bytes, .. }) = (type_byte, frame)
        {
            screen.write(&bytes);
        }
    }
    screen.row(0)
}

#[test]
fn a_resume_counts_the_dropped_connections_keys_and_fences_it() -> Result<(), String> {
    let mut outcome = Err("the scenario did not run".to_owned());
    run_local(async { outcome = scenario().await });
    outcome
}

async fn scenario() -> Result<(), String> {
    {
        let server = SpawnedServer::seeded("default", CommandBuilder::new("/bin/cat"));
        let (mut old, hello_ok) = connect_as(&server.socket, "old", caps()).await;
        let (Some(token), None) = typed_caps(&hello_ok) else {
            return Err(format!("no typed stream in {hello_ok:?}"));
        };
        send_frame(&mut old, &attach_by_name("default")).await;
        let (type_byte, attached) = recv_typed(&mut old).await;
        let FrameKind::Attached { snapshot, .. } = attached else {
            return Err(format!("expected ATTACHED, got {type_byte:#x}"));
        };
        let terminal_id = snapshot
            .resources
            .first()
            .map(|resource| resource.id.clone())
            .ok_or("no pane")?;
        // The old connection watches the empty pane from here on.
        let mut screen = Screen::new(80, 24).map_err(|error| format!("{error:?}"))?;
        key(&mut old, &terminal_id, 'a').await;
        key(&mut old, &terminal_id, 'b').await;
        round_trip(&mut old, 1, &mut screen).await;

        let (mut new, hello_ok) =
            connect_as(&server.socket, "new", caps().with_typed_resume(Some(token))).await;
        assert_eq!(typed_caps(&hello_ok).1, Some(2), "both keys arrived");
        // The old link is still open: what it sends now must not land.
        key(&mut old, &terminal_id, 'c').await;
        round_trip(&mut old, 2, &mut screen).await;

        send_frame(&mut new, &attach_by_name("default")).await;
        recv_until(&mut new, |type_byte, _| {
            (type_byte == TYPE_ATTACHED).then_some(())
        })
        .await;
        key(&mut new, &terminal_id, 'd').await;
        let row = row0_until(&mut old, "d", &mut screen).await;
        assert!(row.starts_with("abd"), "pane shows {row:?}");

        let (_, hello_ok) = connect_as(
            &server.socket,
            "again",
            caps().with_typed_resume(Some(token)),
        )
        .await;
        assert_eq!(typed_caps(&hello_ok).1, None, "a count is read once");
        Ok(())
    }
}
