//! What the phone does over QUIC with its certificate pinned: it attaches,
//! types, resizes, sends a file, and dials again.

use super::*;
use phux_client_runtime::control::{ControlPlane, FileUploadOutcome, TerminalResizeOutcome};

#[test]
fn a_phone_types_resizes_sends_a_file_and_dials_again_over_quic() {
    run_local(async {
        let server = OldServer::setup().listen().start();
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

        let first = client.connection_epoch();
        client.resync();
        wait_until("the second connection", || {
            client.connection_epoch() > first && client.input_ready(&terminal)
        })
        .await;
        wait_for_text(&client, &terminal, "from-the-phone").await;
        client.close();
        server.stop().await;
    });
}

/// Neither the certificate's own pin nor its authority's may be another's.
#[test]
fn a_phone_with_another_pin_never_attaches_over_quic() {
    run_local(async {
        let server = OldServer::setup().listen().start();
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
        server.stop().await;
    });
}
