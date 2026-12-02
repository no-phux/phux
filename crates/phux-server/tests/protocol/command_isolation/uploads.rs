//! `PUT_FILE` admission: the upload quota refuses with a remedy, and a
//! worker held at the disk does not stall a new connection.

use std::time::Duration;

use phux_protocol::ids::FileUploadId;
use phux_protocol::wire::frame::{CommandResult, ErrorCode};
use phux_server_testkit::{WIRE_RECV_TIMEOUT, await_command_result, command, run_local};
use tempfile::TempDir;
use tokio::time::timeout;

use super::{BULK_TEST_LOCK, assert_published, attach, cat_server, put_file, upload};

/// The server-wide upload quota (`PHUX_UPLOAD_MAX_FILES`) refuses a new
/// upload with `RESOURCE_EXHAUSTED` and the remedy.
#[test]
fn a_full_upload_quota_refuses_a_new_upload() {
    run_local(async {
        let _serial = BULK_TEST_LOCK.acquire().await.unwrap();
        let tmp = TempDir::new().unwrap();
        let upload_root = tmp.path().join("uploads");
        let (server, mut stream, terminal_id) = cat_server(tmp, move |cfg| {
            cfg.env.upload_dir = Some(upload_root);
            cfg.env.upload_max_files = Some(1);
        })
        .await;
        upload(
            &mut stream,
            &terminal_id,
            50,
            FileUploadId::new([0x71; 16]).unwrap(),
            b"first",
        )
        .await;
        let second = put_file(
            FileUploadId::new([0x72; 16]).unwrap(),
            terminal_id,
            b"second",
        );
        let CommandResult::Error { code, message } = command(&mut stream, 51, second).await else {
            panic!("the quota must refuse the second upload");
        };
        assert_eq!(code, ErrorCode::ResourceExhausted);
        assert!(message.contains("PHUX_UPLOAD_MAX_FILES"), "{message}");

        drop(stream);
        server.stop().await;
    });
}

#[test]
fn stalled_disk_upload_does_not_block_a_new_connection() {
    run_local(async {
        let _serial = BULK_TEST_LOCK.acquire().await.unwrap();
        let tmp = TempDir::new().unwrap();
        let gate = tmp.path().join("upload-hold");
        std::fs::create_dir(&gate).unwrap();
        let upload_root = tmp.path().join("uploads");
        // SAFETY: nextest runs this test in its own process on a
        // current-thread runtime, and the server that reads this variable
        // has not started yet, so nothing reads the environment concurrently.
        unsafe { std::env::set_var("PHUX_TEST_UPLOAD_HOLD", &gate) };

        let (server, mut stream, terminal_id) = cat_server(tmp, |cfg| {
            cfg.env.upload_dir = Some(upload_root);
        })
        .await;
        let upload_id = FileUploadId::new([0x5d; 16]).unwrap();
        let bytes = b"held disk";

        phux_server_testkit::send_command(&mut stream, 30, put_file(upload_id, terminal_id, bytes))
            .await;

        timeout(WIRE_RECV_TIMEOUT, async {
            while !gate.join("held").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("admitted upload worker must reach the disk-hold barrier");

        timeout(Duration::from_secs(5), async {
            let mut peer = server.connect().await;
            attach(&mut peer).await
        })
        .await
        .expect("HELLO+ATTACH must complete while an admitted upload worker is held");

        tokio::fs::write(gate.join("release"), b"").await.unwrap();
        let held = await_command_result(&mut stream, 30).await;
        assert_published(&held, "held PUT_FILE");

        drop(stream);
        server.stop().await;
        // SAFETY: `stop` joined the server, so its worker threads no longer
        // read the environment; see the `set_var` above.
        unsafe { std::env::remove_var("PHUX_TEST_UPLOAD_HOLD") };
    });
}
