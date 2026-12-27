//! One key's way through the server, and one chunk of output's way back,
//! without the threads and sockets around them.
//!
//! Each stage is the production function, run by the caller in the order the
//! threads would: the read loop's dispatch, the input lane, then (in the
//! engine's fixture) the pane's actor and its writer. So a key costs exactly
//! the same instructions, allocations and locks every time, and each queue it
//! crosses is a handoff between threads. The `icount` bench and
//! `tests/key_path.rs` measure over it; `benchmarks/echo_hops.py` times the real
//! server.

use std::collections::HashSet;
use std::future::ready;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use bytes::BytesMut;
use futures_util::FutureExt as _;
use phux_protocol::caps::{
    BootstrapLimits, BootstrapProfile, BootstrapStreamProfile, ClientCapabilities, Compression,
};
use phux_protocol::ids::{BootstrapId, ResourceId, StreamId};
use phux_protocol::input::key::KeyEvent;
use phux_protocol::policy::{PeerIdentity, TransportType};
use phux_protocol::wire::frame::FrameKind;
use phux_terminal_api::actor::TerminalResource as _;
use tokio::sync::mpsc;
use tokio::task::{JoinSet, LocalSet};
use tokio_util::sync::CancellationToken;

use super::commands::MAX_PENDING_INPUT_RECEIPTS;
use super::dispatch::FrameDispatch;
use super::hello::NegotiatedConnection;
use super::plumbing::ClientPlumbing;
use super::typed::TypedStream;
use super::writer::encode_into_batch;
use crate::resource::ResourceHandle;
use crate::runtime::apps::terminal::attach::{
    OutputPumpContext, OutputPumpStart, PumpFault, run_started_output_pump,
};
use crate::runtime::apps::terminal::input_lane::{ConnectionLane, StagedLane};
use crate::runtime::command_tasks::CommandTasks;
use crate::runtime::forward::Forwards;
use crate::runtime::upgrade::gate::Gate;
use crate::state::{ClientId, DEFAULT_CLIENT_MAILBOX, Outbound, SharedState};
use crate::transport::{FrameReader, FrameWriter};

const CLIENT: ClientId = ClientId(1);

type Failure = Box<dyn std::error::Error>;

/// One attached client typing into one pane.
pub(crate) struct KeyPath {
    state: SharedState,
    pane: ResourceId,
    lane: StagedLane,
    connection: Connection,
    pump: Pin<Box<dyn Future<Output = Option<PumpFault>>>>,
    outbox: mpsc::Receiver<Outbound>,
    scratch: BytesMut,
    batch: BytesMut,
    ends: Vec<usize>,
    // Last: the connection's tasks belong to it.
    _runtime: (LocalSet, tokio::runtime::Runtime),
}

/// What `handle_client` keeps for a connection between frames.
struct Connection {
    token: CancellationToken,
    lane: ConnectionLane,
    plumbing: ClientPlumbing,
    negotiated: Option<NegotiatedConnection>,
    used_attach_ids: HashSet<u32>,
    command_tasks: CommandTasks,
    input_receipts: JoinSet<()>,
    input_receipt_slots: Arc<tokio::sync::Semaphore>,
    held_commands: JoinSet<()>,
    forwards: Forwards,
    typed: TypedStream,
    upgrade_gate: Gate,
}

/// The transport: frames are handed to the dispatcher, and nothing is sent.
struct NoTransport;

impl FrameReader for NoTransport {
    fn read_frame_capped(&mut self, _: u32) -> impl Future<Output = io::Result<Option<BytesMut>>> {
        ready(Ok(None))
    }
}

impl FrameWriter for NoTransport {
    fn write_frame(&mut self, _: &[u8]) -> impl Future<Output = io::Result<()>> {
        ready(Ok(()))
    }
    fn close(&mut self) -> impl Future<Output = io::Result<()>> {
        ready(Ok(()))
    }
}

impl Connection {
    /// Dispatch one frame. Whether that finished without waiting, and left
    /// the connection open.
    fn serve(&mut self, state: &SharedState, framed: &BytesMut) -> bool {
        FrameDispatch {
            state,
            client_id: CLIENT,
            token: &self.token,
            root_token: &self.token,
            lane: Some(&mut self.lane),
            transport: TransportType::UnixSocket,
            route_supports_quic_streams: false,
            plumbing: &mut self.plumbing,
            negotiated: &mut self.negotiated,
            used_attach_ids: &mut self.used_attach_ids,
            command_tasks: &mut self.command_tasks,
            input_receipts: &mut self.input_receipts,
            input_receipt_slots: &self.input_receipt_slots,
            held_commands: &mut self.held_commands,
            forwards: &self.forwards,
            typed: &self.typed,
            upgrade_gate: &self.upgrade_gate,
        }
        .admit_and_dispatch(&mut NoTransport, framed)
        .now_or_never()
        .is_some_and(|flow| flow.is_continue())
    }
}

impl std::fmt::Debug for KeyPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyPath")
            .field("pane", &self.pane)
            .finish_non_exhaustive()
    }
}

impl KeyPath {
    /// A server holding the pane `handle` reaches, and a local client
    /// attached to it.
    ///
    /// # Errors
    ///
    /// When the pane cannot be registered, or a runtime or thread not made.
    pub fn new(handle: ResourceHandle, token: CancellationToken) -> Result<Self, Failure> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let tasks = LocalSet::new();
        let state = SharedState::new();
        let (out, outbox) = mpsc::channel(DEFAULT_CLIENT_MAILBOX);
        let output = handle.output.subscribe();
        let terminal = handle.terminal()?.clone();
        let pane = state.with_mut(|s| -> Result<_, Failure> {
            let (_, pane) = s.seed_session("typing");
            let wire = s.register_resource_handle(pane, handle, token.clone())?;
            s.clients_mut()
                .set_connection_identity(CLIENT, local_peer().into());
            s.set_connection_grant(CLIENT, crate::policy::ConnectionGrant::owner());
            s.attach(
                CLIENT,
                "typing",
                out.clone(),
                ClientCapabilities::default(),
                BootstrapProfile::SynthesizedVtRaw,
                BootstrapLimits::default(),
            )?;
            Ok(wire)
        })?;
        let lane = StagedLane::new(&state, pane.clone())?;
        let pump = OutputPumpContext {
            out_tx: out,
            resize: terminal.resize.clone(),
            wire_terminal_id: pane.clone(),
            stream_id: StreamId::new(1).ok_or("stream id")?,
            initial_bootstrap_id: BootstrapId::new(1).ok_or("bootstrap id")?,
            client_id: CLIENT,
            client_caps: ClientCapabilities::default(),
            profile: BootstrapStreamProfile::SynthesizedVtRaw,
            limits: BootstrapLimits::default(),
            lag_label: "key path",
            // As a session attach, except that a count must not turn on how
            // long the last chunk took.
            stale_skip: false,
            cancel: Some(token.clone()),
            drain: Some(CancellationToken::new()),
            snapshot: Some(terminal.snapshot.clone()),
            last_seq: Some(Arc::default()),
            terminal,
        };
        let pump = Box::pin(async move {
            run_started_output_pump(&pump, OutputPumpStart::at_cut(0), output).await
        });
        let connection = {
            let (_, revocation) = tokio::sync::watch::channel(None);
            let lane = lane.handle().connect();
            tasks.block_on(&runtime, async {
                Connection {
                    command_tasks: CommandTasks::new(token.clone()),
                    plumbing: ClientPlumbing::spawn(NoTransport, CLIENT, revocation),
                    token,
                    lane,
                    negotiated: Some(NegotiatedConnection {
                        client_caps: ClientCapabilities::default(),
                        profile: Some(BootstrapProfile::SynthesizedVtRaw),
                        limits: BootstrapLimits::default(),
                        server_features: phux_protocol::caps::ServerFeatureSet::new(),
                        compression: Compression::None,
                    }),
                    used_attach_ids: HashSet::new(),
                    input_receipts: JoinSet::new(),
                    input_receipt_slots: Arc::new(tokio::sync::Semaphore::new(
                        MAX_PENDING_INPUT_RECEIPTS,
                    )),
                    held_commands: JoinSet::new(),
                    forwards: Forwards::default(),
                    typed: TypedStream::default(),
                    upgrade_gate: state.with(|s| s.upgrade_gate().clone()),
                }
            })
        };
        Ok(Self {
            state,
            pane,
            lane,
            connection,
            pump,
            outbox,
            scratch: BytesMut::new(),
            batch: BytesMut::new(),
            ends: Vec::new(),
            _runtime: (tasks, runtime),
        })
    }

    /// `event` as the client sends it.
    #[must_use]
    pub fn frame(&self, event: KeyEvent) -> BytesMut {
        let mut framed = BytesMut::new();
        FrameKind::InputKey {
            terminal_id: self.pane.clone(),
            event,
        }
        .encode(&mut framed);
        framed
    }

    /// The read loop's turn: decode, authorize and route one frame, writing
    /// it to the PTY when it may go inline.
    ///
    /// # Panics
    ///
    /// When the frame ended the connection, or its dispatch had to wait.
    pub fn receive(&mut self, framed: &BytesMut) {
        assert!(
            self.connection.serve(&self.state, framed),
            "a key is one turn"
        );
    }

    /// The input lane's turn. Returns how many inputs it took.
    pub(crate) fn run_lane(&mut self) -> usize {
        self.lane.serve()
    }

    /// The output pump's and the socket writer's turn: every chunk the pane
    /// broadcast, encoded for the client. Returns the bytes that took.
    ///
    /// # Panics
    ///
    /// When the pump ended.
    pub(crate) fn forward_output(&mut self) -> usize {
        let mut context = Context::from_waker(Waker::noop());
        assert!(
            matches!(self.pump.as_mut().poll(&mut context), Poll::Pending),
            "the pump outlives the pane"
        );
        self.batch.clear();
        self.ends.clear();
        while let Ok(message) = self.outbox.try_recv() {
            let _ = encode_into_batch(
                message,
                Compression::None,
                &mut self.scratch,
                &mut self.batch,
                &mut self.ends,
            );
        }
        self.batch.len()
    }
}

fn local_peer() -> PeerIdentity {
    PeerIdentity {
        uid: nix::unistd::geteuid().as_raw(),
        pid: None,
        exe_path: None,
        mcp_host_key: None,
        transport: TransportType::UnixSocket,
        source_addr: None,
    }
}
