//! The seed pane's size with its attach (`features_ext2.ATTACH_SIZE`).

use super::*;

/// `features_ext2.ATTACH_SIZE` (`phux-4hqmt.5`): the seed pane's attach
/// carries the phone's size, so the server's one screen of it is already
/// the phone's and no `RESIZE_TERMINAL` follows it.
#[test]
fn phone_create_session_sends_the_seed_size_with_its_attach() {
    let (client, mut rt) = org_phone_with(&[ServerFeatureExt2::AttachSize]);
    rt.update(|d, _| d.phone_create_session());
    rt.frame(0.0);
    let (create_req, operation) = take_session_create(&client, "rune-1");
    poll_once(&mut rt);
    let key = SessionKey::new([7; 16]).expect("session key");
    let seed = ResourceId::local(4);
    answer_created_receipt(&client, create_req, operation, key, &seed, SERVER);
    poll_once(&mut rt);

    let rtt2 = outbound_frames(&client);
    let size = rtt2
        .iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                command:
                    Command::AttachResource {
                        terminal_id, size, ..
                    },
                ..
            } if *terminal_id == seed => Some(*size),
            _ => None,
        })
        .expect("RTT 2 subscribes to the seed pane");
    // The size the phone fitted the seed to, sent ahead of its first frame.
    let ((cols, rows), cell) = rt.state.connection.fitted[&seed];
    assert_eq!(
        size,
        Some(phux_protocol::wire::frame::AttachSize {
            cols,
            rows,
            cell_px: Some(cell),
        })
    );
    assert!(
        !rtt2
            .iter()
            .any(|frame| matches!(frame, FrameKind::ResizeTerminal { .. })),
        "the attach carries the size: {rtt2:?}"
    );
}
