use super::*;
use crate::runtime::config::ServerError;
use crate::runtime::listeners::remote::remote_token_store;
use crate::runtime::listeners::{
    AutoOverlayPorts, auto_overlay_gate_open, serve_auto_overlay_listeners,
};
use crate::runtime::posture::startup_policy;
use crate::state::ClientId;
use phux_protocol::caps::ClientCapabilities;
use phux_protocol::wire::frame::{AttachTarget, ErrorCode, FrameKind, ViewportInfo};
use phux_protocol::wire::{ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;
use tokio::runtime::Builder;
use tokio::task::{JoinSet, LocalSet};
use tokio_util::sync::CancellationToken;

fn write_resume_fd(blob: &crate::upgrade::blob::StateBlob) -> std::os::fd::RawFd {
    use std::io::Write;
    use std::os::fd::IntoRawFd;
    let mut file = tempfile::tempfile().expect("tempfile");
    file.write_all(&blob.to_bytes().expect("serialize"))
        .expect("write blob");
    file.into_raw_fd()
}

fn bind_resume_listener(dir: &tempfile::TempDir) -> (std::path::PathBuf, std::os::fd::RawFd) {
    use std::os::fd::IntoRawFd;
    let path = dir.path().join("resume.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
    (path, listener.into_raw_fd())
}

/// Bound on waits for frames already handed to the mailbox; generous so
/// a loaded machine does not produce false failures.
const MAILBOX_DEADLINE: Duration = Duration::from_secs(30);

const fn frame_name(frame: &FrameKind) -> &'static str {
    match frame {
        FrameKind::Attached { .. } => "ATTACHED",
        FrameKind::BootstrapBegin { .. } => "BEGIN",
        FrameKind::BootstrapChunk { .. } => "CHUNK",
        FrameKind::BootstrapReady { .. } => "READY",
        FrameKind::AttachReady { .. } => "ATTACH_READY",
        _ => "OTHER",
    }
}

/// An organization whose Inbox and `bare` have no arrangement, and whose
/// `arranged` session already has `arrangement_key`.
fn org_with_one_arrangement() -> (phux_core::Org, phux_core::ArrangementKey) {
    use phux_core::{
        Arrangement, ArrangementKey, ArrangementOwner, AuthorityId, InstanceId, Org, Revision,
        SessionKey, Stamp,
    };

    let inbox_key = SessionKey::from_bytes([2; 16]);
    let arranged_key = SessionKey::from_bytes([4; 16]);
    let bare_key = SessionKey::from_bytes([6; 16]);
    let arrangement_key = ArrangementKey::from_bytes([5; 16]);
    let org = Org::new(
        AuthorityId::from_bytes([1; 16]),
        inbox_key,
        InstanceId::from_bytes([3; 16]),
        Stamp(1_000),
    );
    let inbox = org
        .sessions()
        .find(|session| session.key == inbox_key)
        .unwrap()
        .clone();
    let mut arranged = inbox.clone();
    arranged.key = arranged_key;
    arranged.name = "arranged".to_owned();
    arranged.arrangement = Some(arrangement_key);
    let mut bare = inbox.clone();
    bare.key = bare_key;
    bare.name = "bare".to_owned();
    let arrangement = Arrangement {
        key: arrangement_key,
        owner: ArrangementOwner::Session(arranged_key),
        groups: Vec::new(),
        revision: Revision::FIRST,
    };
    let org = Org::restore(
        *org.authority(),
        org.instance(),
        [inbox, arranged, bare],
        std::iter::empty::<phux_core::Resource>(),
        [arrangement],
        std::iter::empty::<phux_core::Receipt>(),
    )
    .unwrap();
    (org, arrangement_key)
}

mod attachment;
mod geometry;
mod lifecycle;
mod listeners;
mod organization;
mod palette;
mod size_lock;
mod upgrade;
