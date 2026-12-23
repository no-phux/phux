//! Field wave 9 (phux-4hqmt.5): a phone pane opened on a lossy link. Its
//! size used to go out right behind its `ATTACH_RESOURCE`, so the server sent
//! the first screen at the old size and then the screen again at the
//! phone's. With `features_ext2.ATTACH_SIZE` the attach carries the size and
//! the one screen sent is already the phone's.

use super::*;
use phux_client_runtime::control::ControlPlane;

mod first;
use phux_protocol::wire::frame::AttachSize;
use phux_server::LaunchCommand;
use phux_server_testkit::{
    SOCKET_CONNECT_DEADLINE, WIRE_RECV_TIMEOUT, join_after_shutdown, recv_typed_before,
    spawn_server_with_seed_cmd, wait_for_raw_socket,
};

/// The phone's stage, in cells and cell pixels.
const PHONE: AttachSize = AttachSize {
    cols: 44,
    rows: 30,
    cell_px: Some((18, 36)),
};

/// What crossed the wire for one open.
#[derive(Debug)]
struct Open {
    /// Bytes ahead of the first screen at the phone's size.
    ahead: usize,
    /// That screen's own bytes, BEGIN through READY.
    screen: usize,
    /// Screens of the terminal sent, through a quiet spell after the last.
    screens: usize,
}

async fn flush(plane: &mut ControlPlane, socket: &mut UnixStream) {
    for bytes in plane.take_outbound() {
        socket.write_all(&bytes).await.unwrap();
    }
}

/// A server whose terminal 1 (80x24) holds 1500 lines of scrollback, and a
/// browsing, Rune-like plane connected to it that lists the terminal.
async fn connect(dir: &TempDir) -> (phux_server_testkit::ServerHandles, ControlPlane, UnixStream) {
    let path = dir.path().join("attach-size.sock");
    let ready = dir.path().join("ready");
    let mut command = LaunchCommand::new("/bin/sh");
    command.args(["-c", &format!(
        "i=0; while [ $i -lt 1500 ]; do printf 'scrollback-line-%04d the quick brown fox jumps\\r\\n' \"$i\"; \
         i=$((i+1)); done; : > '{}'; while :; do sleep 1; done",
        ready.display()
    )]);
    let server = spawn_server_with_seed_cmd(path.clone(), "phone", command);
    let mut socket = wait_for_raw_socket(&path, SOCKET_CONNECT_DEADLINE).await;
    wait_until("seed scrollback", || ready.exists()).await;
    let mut plane = ControlPlane::new(
        std::time::Instant::now(),
        ControlOptions {
            attach: None,
            viewport: (0, 0),
            ..ControlOptions::default()
        },
    );
    plane.connection_opened();
    flush(&mut plane, &mut socket).await;
    let deadline = tokio::time::Instant::now() + WIRE_RECV_TIMEOUT;
    while plane.status() != Status::Attached
        || !plane.topology().is_some_and(|topology| {
            topology
                .panes
                .iter()
                .any(|p| p.terminal_id == ResourceId::local(1))
        })
    {
        let (_, frame) = recv_typed_before(&mut socket, deadline).await.unwrap();
        plane.feed(frame).unwrap();
        flush(&mut plane, &mut socket).await;
    }
    (server, plane, socket)
}

/// Open terminal 1 at the phone's size. With `carry`, the size rides the
/// attach; without, it goes right behind it as a `RESIZE_TERMINAL`, which
/// is what a server without the capability gets.
async fn open(carry: bool) -> Open {
    let dir = TempDir::new().unwrap();
    let ((shutdown, server), mut plane, mut socket) = connect(&dir).await;
    let terminal = ResourceId::local(1);
    if carry {
        plane.set_attach_size(&terminal, PHONE);
    }
    assert_ne!(plane.attach_terminal(&terminal), 0);
    assert_eq!(plane.attach_sent_size(&terminal), carry.then_some(PHONE));
    if !carry {
        plane.queue_frame(&FrameKind::ResizeTerminal {
            terminal_id: terminal.clone(),
            cols: PHONE.cols,
            rows: PHONE.rows,
            cell_px: PHONE.cell_px,
        });
    }
    flush(&mut plane, &mut socket).await;
    let open = measure(&mut plane, &mut socket).await;
    assert_eq!(
        plane
            .publication()
            .acquire(&terminal)
            .map(|frame| (frame.cols, frame.rows)),
        Some((PHONE.cols, PHONE.rows))
    );
    drop((plane, socket));
    join_after_shutdown(shutdown, server).await;
    open
}

/// Read until the first screen at the phone's size has landed and several
/// 50 ms resize debounces have passed without another screen.
async fn measure(plane: &mut ControlPlane, socket: &mut UnixStream) -> Open {
    let deadline = tokio::time::Instant::now() + WIRE_RECV_TIMEOUT;
    let mut open = Open {
        ahead: 0,
        screen: 0,
        screens: 0,
    };
    let mut at_size = None;
    let mut quiet_until = None;
    loop {
        let until = quiet_until.unwrap_or(deadline);
        let Ok(framed) =
            tokio::time::timeout_at(until, phux_server_testkit::recv_framed(socket)).await
        else {
            assert!(quiet_until.is_some(), "no screen at the phone's size");
            return open;
        };
        let (frame, _) = FrameKind::decode(&framed).unwrap();
        let generation = match &frame {
            FrameKind::BootstrapBegin {
                bootstrap_id,
                cols,
                rows,
                ..
            } => {
                open.screens += 1;
                if at_size.is_none() && (*cols, *rows) == (PHONE.cols, PHONE.rows) {
                    at_size = Some(*bootstrap_id);
                }
                Some(*bootstrap_id)
            }
            FrameKind::BootstrapChunk { bootstrap_id, .. } => Some(*bootstrap_id),
            FrameKind::BootstrapReady { bootstrap_id, .. } => {
                if Some(*bootstrap_id) == at_size {
                    quiet_until.get_or_insert_with(|| {
                        tokio::time::Instant::now() + std::time::Duration::from_millis(300)
                    });
                }
                Some(*bootstrap_id)
            }
            _ => None,
        };
        if at_size.is_none() {
            open.ahead += framed.len();
        } else if generation == at_size {
            open.screen += framed.len();
        }
        plane.feed(frame).unwrap();
        flush(plane, socket).await;
    }
}

#[test]
fn a_sized_attach_sends_one_screen_already_at_the_phone_size() {
    run_local(async {
        // Measured: behind, 17663 bytes (the 80x24 screen) ahead of the
        // 24034-byte screen at the phone's size; with, 535 bytes of replies.
        let resized = open(false).await;
        let sized = open(true).await;
        assert_eq!(resized.screens, 2, "{resized:?}");
        assert!(resized.ahead > 10 * 1024, "{resized:?}");
        assert_eq!(sized.screens, 1, "{sized:?}");
        // Only replies and events lead it, no screen at the old size.
        assert!(sized.ahead < 1024, "{sized:?}");
        assert_eq!(sized.screen, resized.screen, "the same screen, once");
    });
}
