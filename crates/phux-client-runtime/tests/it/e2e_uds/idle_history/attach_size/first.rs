//! The first pane a phone shows after it connects. Its session's `ATTACH`
//! (not `ATTACH_RESOURCE`) brings it, and that carries no per-terminal
//! size: the phone's size went right behind it, so the server sent the
//! screen at the old size and then again at the phone's. A hinted size now
//! goes just ahead of that `ATTACH`, and the one screen sent is the phone's.

use super::*;
use phux_protocol::ids::SessionId;
use phux_protocol::wire::frame::AttachTarget;

/// Select terminal 1's session on a fresh connection, the phone's size
/// hinted ahead (`hint`) or sent right behind the `ATTACH`, as a phone
/// without the hint does.
async fn first_open(hint: bool) -> Open {
    let dir = TempDir::new().unwrap();
    let ((shutdown, server), mut plane, mut socket) = connect(&dir).await;
    let terminal = ResourceId::local(1);
    let session = plane
        .topology()
        .and_then(|topology| topology.pane(&terminal).map(|pane| pane.session_id))
        .expect("terminal 1's session");
    if hint {
        plane.set_attach_size(&terminal, PHONE);
    }
    assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(session))));
    assert!(plane.terminal_attach_pending(&terminal));
    assert_eq!(plane.attach_sent_size(&terminal), hint.then_some(PHONE));
    if !hint {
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

#[test]
fn the_first_session_attach_sends_one_screen_already_at_the_phone_size() {
    run_local(async {
        // Measured: behind, 18080 bytes (the 80x24 screen) ahead of the
        // 24034-byte screen at the phone's size; ahead, 771 bytes of replies.
        let behind = first_open(false).await;
        let ahead = first_open(true).await;
        assert_eq!(behind.screens, 2, "{behind:?}");
        assert!(behind.ahead > 10 * 1024, "{behind:?}");
        assert_eq!(ahead.screens, 1, "{ahead:?}");
        // Only the attach's replies lead it, no screen at the old size.
        assert!(ahead.ahead < 2 * 1024, "{ahead:?}");
        assert_eq!(ahead.screen, behind.screen, "the same screen, once");
    });
}
