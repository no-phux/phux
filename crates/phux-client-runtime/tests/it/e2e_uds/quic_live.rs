//! What the phone does over QUIC with its certificate pinned: it attaches,
//! types, resizes, sends a file, and dials again.

use super::*;
use phux_client_runtime::control::{ControlPlane, FileUploadOutcome, TerminalResizeOutcome};
use phux_protocol::wire::frame::Scope;

#[test]
fn a_phone_types_resizes_sends_a_file_and_dials_again_over_quic() {
    run_local(async {
        let server = OldServer::setup().listen().start().unwrap();
        let target = device::quic(&server, device::FULL);
        let client = Runtime::connect(target, options()).unwrap();
        wait_for_status(&client, Status::Attached).await;
        let terminal = spawn_cat(&client).await;
        assert!(send_text(&client, &terminal, "from-the-phone"));
        wait_for_text(&client, &terminal, "from-the-phone").await;

        let resized = client.with_control(|control| control.resize_terminal(&terminal, 52, 11));
        assert_eq!(resized, TerminalResizeOutcome::Queued);
        wait_until("the new size", || {
            let frame = client.acquire(&terminal);
            frame.is_some_and(|frame| (frame.cols, frame.rows) == (52, 11))
        })
        .await;

        let photo: Vec<u8> = (0..300_000_u32).flat_map(u32::to_le_bytes).collect();
        let transfer = client.put_file(terminal.clone(), "png".to_owned(), photo.clone());
        let mut receipts = Vec::new();
        wait_until("the file's receipt", || {
            receipts = client.with_control(ControlPlane::take_file_upload_receipts);
            !receipts.is_empty()
        })
        .await;
        assert_eq!(receipts[0].transfer_id, transfer);
        assert_eq!(
            receipts[0].outcome,
            FileUploadOutcome::Completed,
            "{receipts:?}"
        );
        let path = receipts[0].path.as_deref().unwrap();
        assert!(
            std::fs::read(path).unwrap() == photo,
            "{path} is another file"
        );

        // Another network: the same connection, over a new socket.
        let first = client.connection_epoch();
        client.network_path_changed();
        assert!(send_text(&client, &terminal, "-elsewhere"));
        wait_for_text(&client, &terminal, "-elsewhere").await;
        assert_eq!(client.connection_epoch(), first, "no second dial");

        client.resync();
        wait_until("the second connection", || {
            client.connection_epoch() > first && client.input_ready(&terminal)
        })
        .await;
        wait_for_text(&client, &terminal, "from-the-phone").await;
        client.close();
        server.stop().await.unwrap();
    })
    .unwrap();
}

/// A watched key of the whole server, such as the plan usage: what it says,
/// what it says next, and that it is gone.
#[test]
fn a_phone_follows_a_global_key_over_quic() {
    const KEY: &str = "phux.usage/v1";
    run_local(async {
        let server = OldServer::setup().listen().start().unwrap();
        let client = Runtime::connect(device::quic(&server, device::FULL), options()).unwrap();
        wait_for_status(&client, Status::Attached).await;
        let asked = client.with_control(|control| control.watch_global_metadata(KEY.to_owned()));
        assert_ne!(asked, 0);
        let mut owner = phux_old_server::connect(&server.socket).await.unwrap();
        for value in [Some(b"{\"v\":1}"), Some(b"{\"v\":2}"), None] {
            let (request_id, scope, key) = (1, Scope::Global, KEY.to_owned());
            let write = match value.map(|value| value.to_vec()) {
                Some(value) => FrameKind::SetMetadata {
                    request_id,
                    scope,
                    key,
                    value,
                },
                None => FrameKind::DeleteMetadata {
                    request_id,
                    scope,
                    key,
                },
            };
            send_frame(&mut owner, &write).await.unwrap();
            wait_until("what the key says now", || {
                let seen = client.with_control(ControlPlane::take_global_metadata);
                seen.iter()
                    .any(|seen| seen.key == KEY && seen.value.as_deref() == value.map(|v| &v[..]))
            })
            .await;
        }
        client.close();
        server.stop().await.unwrap();
    })
    .unwrap();
}

/// Neither the certificate's own pin nor its authority's may be another's.
#[test]
fn a_phone_with_another_pin_never_attaches_over_quic() {
    run_local(async {
        let server = OldServer::setup().listen().start().unwrap();
        let right = device::quic(&server, device::FULL);
        let mut leaf = right.clone();
        leaf.authority.ca = None;
        leaf.cert_fingerprint = Some("00".repeat(32));
        let mut authority = right;
        authority.authority.ca = Some(format!("sha256:{}", "00".repeat(32)));
        for (wrong, why) in [(leaf, "fingerprint"), (authority, "certificate authority")] {
            let client = Runtime::connect(wrong, options()).unwrap();
            wait_until("the refusal", || client.last_error().is_some()).await;
            let error = client.last_error().unwrap();
            assert!(error.contains(why), "{error}");
            assert!(!client.with_control(|control| control.attached_once()));
            client.close();
        }
        server.stop().await.unwrap();
    })
    .unwrap();
}
