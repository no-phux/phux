//! `docs/protocol.md#framing`: a frame `length` outside `1..=16_777_216` (or
//! past `MAX_PRE_HELLO_FRAME_LEN` before `HELLO` completes) earns
//! `ERROR { FRAME_TOO_LARGE }` (uncorrelated, naming the length), then the
//! fatal-close tail `DETACHED { PROTOCOL_ERROR }` and EOF.

use std::time::Duration;

use phux_protocol::wire::frame::{
    Command, ErrorCode, FrameKind, MAX_FRAME_LEN, MAX_PRE_HELLO_FRAME_LEN,
};
use tokio::io::AsyncWriteExt;

use phux_server_testkit::{
    expect_protocol_error_close, recv_typed, run_local, send_frame, spawn_server_connected,
};

#[test]
fn out_of_range_frame_lengths_get_error_then_close() {
    run_local(async {
        let (server, _first) = spawn_server_connected(None).await;
        // One past the cap, zero (no room for the type byte), and all-ones.
        for length in [MAX_FRAME_LEN + 1, 0, u32::MAX] {
            let mut stream = server.connect().await;
            stream.write_all(&length.to_be_bytes()).await.unwrap();
            stream.flush().await.unwrap();
            let (_, frame) = recv_typed(&mut stream).await;
            let FrameKind::Error {
                request_id,
                code,
                message,
            } = frame
            else {
                panic!("length {length}: expected ERROR, got {frame:?}");
            };
            assert_eq!(request_id, None, "a framing violation is uncorrelated");
            assert_eq!(code, ErrorCode::FrameTooLarge);
            assert_eq!(code.as_wire(), 4);
            assert!(message.contains(&length.to_string()), "{message:?}");
            expect_protocol_error_close(&mut stream, Duration::from_secs(5)).await;
        }
    });
}

#[test]
fn pre_hello_frames_over_cap_get_error_then_close_while_post_hello_uses_full_cap() {
    run_local(async {
        let (server, mut connected) = spawn_server_connected(None).await;
        // Both directly on connect and after a legal pre-HELLO PING, a frame
        // past MAX_PRE_HELLO_FRAME_LEN is refused before its body is read.
        for (send_ping_first, length) in [
            (false, MAX_PRE_HELLO_FRAME_LEN + 1),
            (false, MAX_FRAME_LEN),
            (true, MAX_PRE_HELLO_FRAME_LEN + 1),
        ] {
            let mut stream = server.connect_raw().await;
            if send_ping_first {
                send_frame(&mut stream, &FrameKind::Ping { nonce: 7 }).await;
                let (_, pong) = recv_typed(&mut stream).await;
                assert_eq!(pong, FrameKind::Pong { nonce: 7 });
            }
            stream.write_all(&length.to_be_bytes()).await.unwrap();
            stream.flush().await.unwrap();
            let (_, frame) = recv_typed(&mut stream).await;
            let FrameKind::Error {
                request_id,
                code,
                message,
            } = frame
            else {
                panic!("length {length}: expected ERROR, got {frame:?}");
            };
            assert_eq!(request_id, None, "a framing violation is uncorrelated");
            assert_eq!(code, ErrorCode::FrameTooLarge);
            assert!(message.contains(&length.to_string()), "{message:?}");
            assert!(
                message.contains(&MAX_PRE_HELLO_FRAME_LEN.to_string()),
                "{message:?}"
            );
            expect_protocol_error_close(&mut stream, Duration::from_secs(5)).await;
        }

        // After HELLO completes, frames above MAX_PRE_HELLO_FRAME_LEN succeed.
        let big_name = "a".repeat(MAX_PRE_HELLO_FRAME_LEN as usize + 512);
        send_frame(
            &mut connected,
            &FrameKind::Command {
                request_id: 1,
                command: Command::DetachClients {
                    session: Some(big_name),
                },
            },
        )
        .await;
        let (_, reply) = recv_typed(&mut connected).await;
        assert!(
            matches!(reply, FrameKind::CommandResult { request_id: 1, .. }),
            "post-HELLO frame above pre-HELLO cap should reach dispatch, got {reply:?}"
        );
    });
}
