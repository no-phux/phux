//! Events a live server delivers to the mobile drain: a remote program's
//! clipboard write and a watched Global metadata key.

use super::servers::QuicServer;
use super::*;
use phux_old_server::Result;

/// The owner (the server's own socket) writes or deletes one Global key and
/// reads it back, so the write has landed before this returns.
fn owner_writes(socket: &std::path::Path, key: &str, value: Option<&[u8]>) -> Result<()> {
    use phux_protocol::wire::frame::{FrameKind, Scope};
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let mut owner = phux_old_server::connect(socket).await?;
        let frame = value.map_or_else(
            || FrameKind::DeleteMetadata {
                request_id: 1,
                scope: Scope::Global,
                key: key.to_owned(),
            },
            |value| FrameKind::SetMetadata {
                request_id: 1,
                scope: Scope::Global,
                key: key.to_owned(),
                value: value.to_vec(),
            },
        );
        phux_old_server::send_frame(&mut owner, &frame).await?;
        phux_old_server::send_frame(
            &mut owner,
            &FrameKind::GetMetadata {
                request_id: 2,
                scope: Scope::Global,
                key: key.to_owned(),
            },
        )
        .await?;
        phux_old_server::recv_until(&mut owner, |frame| {
            matches!(frame, FrameKind::MetadataValue { request_id: 2, .. }).then_some(())
        })
        .await
    })
}

/// Poll the phone until a watched value equal to `want` arrives.
fn wait_for_global(remote: &RemoteClient, want: &WireGlobalMetadata) {
    let deadline = Instant::now() + DEADLINE;
    loop {
        let _ = remote.take_events();
        if remote.take_global_metadata().contains(want) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {want:?}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// A paired phone (the scope `phux pair` enrolls) reads and watches an
/// owner-written Global key such as `phux.usage/v1`: the stored value, a
/// change, and a delete all reach `take_global_metadata`.
#[test]
fn a_paired_phone_reads_and_watches_a_global_metadata_key() -> Result<()> {
    const KEY: &str = "phux.usage/v1";
    let server = QuicServer::start()?;
    let phone = server.phone();
    assert_eq!(phone.watch_global_metadata(KEY.to_owned()), 0, "offline");
    phone.connect().expect("connect");
    phone.attach_session(SESSION.to_owned());
    wait_for(&phone, |remote| remote.status() == WireStatus::Attached);

    owner_writes(&server.old.socket, KEY, Some(b"{\"v\":1}"))?;
    assert_ne!(phone.watch_global_metadata(KEY.to_owned()), 0);
    let value = |bytes: Option<&[u8]>| WireGlobalMetadata {
        key: KEY.to_owned(),
        value: bytes.map(<[u8]>::to_vec),
    };
    wait_for_global(&phone, &value(Some(b"{\"v\":1}")));

    owner_writes(&server.old.socket, KEY, Some(b"{\"v\":2}"))?;
    wait_for_global(&phone, &value(Some(b"{\"v\":2}")));
    owner_writes(&server.old.socket, KEY, None)?;
    wait_for_global(&phone, &value(None));
    phone.stop_connection();
    Ok(())
}
