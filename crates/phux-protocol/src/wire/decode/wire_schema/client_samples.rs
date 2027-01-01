//! One sample per `Command` variant and per client-originated `FrameKind`
//! variant, with its optional fields both set and unset. The matches below are
//! exhaustive, so a new variant does not compile until it has an index, and the
//! tests then fail until it has a sample.

use std::collections::BTreeSet;

use bytes::Bytes;

use crate::caps::ClientCapabilities;
use crate::ids::{
    BootstrapId, FileUploadId, GroupId, IdempotencyKey, InputOperationId, ResourceId, ResourceKind,
    SatelliteHost, SessionId, StreamId,
};
use crate::input::InputEvent;
use crate::input::focus::FocusEvent;
use crate::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use crate::input::mouse::{MouseAction, MouseButton, MouseEvent};
use crate::input::paste::{PasteEvent, PasteTrust};
use crate::wire::frame::*;

fn terminal() -> ResourceId {
    ResourceId::local(7)
}

fn upload() -> FileUploadId {
    FileUploadId::new([1; 16]).unwrap()
}

/// The commands whose answer or effect covers a list of panes.
fn pane_list_samples() -> [Command; 5] {
    [
        Command::HoldClose {
            ids: vec![terminal()],
            grace_ms: 60_000,
            end_session: false,
        },
        Command::HoldClose {
            ids: vec![terminal()],
            grace_ms: 60_000,
            end_session: true,
        },
        Command::ReopenClosed {
            ids: vec![terminal()],
        },
        Command::ReopenClosed { ids: vec![] },
        Command::Search {
            query: crate::search::SearchQuery {
                panes: vec![terminal()],
                text: "error".to_owned(),
                exact: true,
                each: 20,
                limit: 200,
                after: Some(crate::search::SearchAt {
                    pane: 0,
                    up: 4_096,
                    rows: 50_000,
                    hits: 3,
                }),
            },
        },
    ]
}

/// One sample per forwarding op, then each bounded op at the largest values
/// the decoder accepts.
fn forward_samples() -> Vec<Command> {
    use crate::forward::{
        ForwardOp, ForwardSpec, MAX_AGENT_MESSAGE_BYTES, MAX_FORWARD_ADDR_BYTES,
        MAX_FORWARD_CHUNK_BYTES,
    };
    let spec = |host: String| ForwardSpec {
        listen_host: host.clone(),
        listen_port: u16::MAX,
        host,
        port: u16::MAX,
    };
    let longest = "x".repeat(MAX_FORWARD_ADDR_BYTES);
    [
        ForwardOp::OpenUnix {
            path: "/run/user/1000/app.sock".to_owned(),
        },
        ForwardOp::OpenUnix {
            path: "/".repeat(crate::forward::MAX_FORWARD_UNIX_PATH_BYTES),
        },
        ForwardOp::Listen {
            spec: spec("localhost".to_owned()),
        },
        ForwardOp::Announce {
            spec: spec("127.0.0.1".to_owned()),
        },
        ForwardOp::Stop { listener: 1 },
        ForwardOp::Listen {
            spec: spec(longest.clone()),
        },
        ForwardOp::Announce {
            spec: spec(longest),
        },
        ForwardOp::Stop { listener: u64::MAX },
        ForwardOp::Open {
            addr: "localhost".to_owned(),
            port: 3000,
        },
        ForwardOp::Read {
            id: 1,
            max_bytes: 1,
        },
        ForwardOp::Write {
            id: 1,
            bytes: vec![1],
            fin: false,
        },
        ForwardOp::Close { id: 1 },
        ForwardOp::AgentOffer,
        ForwardOp::AgentReply {
            id: 1,
            message: vec![crate::forward::SSH_AGENT_FAILURE],
        },
        ForwardOp::Open {
            addr: "x".repeat(MAX_FORWARD_ADDR_BYTES),
            port: u16::MAX,
        },
        ForwardOp::Read {
            id: u64::MAX,
            max_bytes: u32::try_from(MAX_FORWARD_CHUNK_BYTES).unwrap(),
        },
        ForwardOp::Write {
            id: u64::MAX,
            bytes: vec![0xa5; MAX_FORWARD_CHUNK_BYTES],
            fin: false,
        },
        ForwardOp::Write {
            id: 1,
            bytes: Vec::new(),
            fin: true,
        },
        ForwardOp::AgentReply {
            id: u64::MAX,
            message: vec![5; MAX_AGENT_MESSAGE_BYTES],
        },
    ]
    .into_iter()
    .map(|op| Command::Forward { op })
    .chain([Command::Forward {
        op: ForwardOp::List,
    }])
    .collect()
}

fn operation() -> IdempotencyKey {
    IdempotencyKey::new([3; 16]).unwrap()
}

fn session_key() -> crate::ids::SessionKey {
    crate::ids::SessionKey::new([4; 16]).unwrap()
}

fn resource_key() -> crate::ids::ResourceKey {
    crate::ids::ResourceKey::new([5; 16]).unwrap()
}

include!("client_samples/command_samples.rs");
include!("client_samples/native_samples.rs");
include!("client_samples/frame_samples.rs");
include!("client_samples/metadata_samples.rs");

/// Every client-originated frame shape. The
/// wire schema samples these too, so each optional field appears both set
/// and unset.
pub(crate) fn frame_samples() -> Vec<FrameKind> {
    let mut samples = connection_samples();
    samples.extend(input_samples());
    samples.extend(stream_samples());
    samples.extend(metadata_samples());
    samples.extend(spawn_samples());
    samples.extend(host_samples());
    samples
}

#[test]
fn every_command_variant_has_a_sample() {
    let covered: BTreeSet<usize> = command_samples().iter().map(command_variant).collect();
    assert_eq!(covered, (0..COMMAND_VARIANTS).collect());
}

#[test]
fn every_client_frame_variant_has_a_sample() {
    let covered: BTreeSet<usize> = frame_samples()
        .iter()
        .filter_map(client_frame_variant)
        .collect();
    assert_eq!(covered, (0..CLIENT_FRAME_VARIANTS).collect());
}

/// Whether a client may send `frame`, which its type byte says too.
pub(super) fn is_of_a_client(frame: &FrameKind) -> bool {
    let is = client_frame_variant(frame).is_some();
    assert_eq!(is, frame.type_byte() & 0x80 == 0, "{frame:?}");
    is
}
