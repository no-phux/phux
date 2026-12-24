//! An attached replica seeded through real HELLO/attach/bootstrap frames.

mod paged;

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use phux_client_runtime::control::{ControlOptions, ControlPlane, PredictionStyle};
use phux_client_runtime::engine::ViewSource;
use phux_client_runtime::{Client, Runtime, ViewId};
use phux_protocol::caps::{
    BootstrapLimits, ServerCapabilities, ServerFeatureExt, ServerFeatureExtSet,
};
use phux_protocol::ids::{AuthorityId, ResourceId, Revision, SessionId, SessionKey, WindowId};
use phux_protocol::wire::frame::{
    AttachTarget, Command, CommandValue, FrameKind, OrganizationPage, SessionRecord,
};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};
use phux_wire_fixtures::{HelloOk, attached, bootstrap_frames, decode_one, output};

pub(crate) const FILL: &str =
    "terminal workload terminal workload terminal workload terminal workload ";

/// The organization authority the fixture server keeps across restarts:
/// session `n`'s durable key is `[n; 16]` in it.
pub(crate) const DURABLE_AUTHORITY: [u8; 16] = [0x0A; 16];

pub(crate) struct Replica {
    pub client: Arc<Client>,
    pub views: Vec<ViewId>,
    pub terminal: ResourceId,
    pub sources: Vec<ViewSource>,
    shape: Shape,
    /// The incarnation the last HELLO named, and how many times it attached.
    server: Cell<(u8, u64)>,
    seq: u64,
    /// What [`Self::serve`] owes the window: each stream it asked for, the
    /// call it is due on, and the calls so far.
    owed: RefCell<Vec<(u32, u32, ResourceId)>>,
    calls: Cell<u32>,
}

/// What every connection to the fixture server serves.
#[derive(Clone, Copy)]
struct Shape {
    size: (u16, u16),
    terminals: u32,
    sessions: u32,
    streamed: u32,
    capabilities: ServerCapabilities,
    /// Only the home session's terminals are streamed at the attach: the
    /// rest wait for the window to ask ([`Replica::serve`]).
    home_only: bool,
    /// What a native server's terminals hold ([`Replica::paged`]).
    checkpoint: Option<&'static paged::Checkpoint>,
}

impl Replica {
    pub(crate) fn new(cols: u16, rows: u16, terminals: u32) -> Self {
        Self::with_capabilities(cols, rows, terminals, ServerCapabilities::new())
    }

    pub(crate) fn with_capabilities(
        cols: u16,
        rows: u16,
        terminals: u32,
        capabilities: ServerCapabilities,
    ) -> Self {
        Self::spread(cols, rows, terminals, 1, capabilities)
    }

    /// [`Self::new`] on a server that serves the organization, so each
    /// session has a durable authority and key: a new incarnation
    /// ([`Self::replace_server`]) recovers the session only through those.
    pub(crate) fn durable(cols: u16, rows: u16, terminals: u32) -> Self {
        Self::with_capabilities(cols, rows, terminals, organized(ServerCapabilities::new()))
    }

    /// `terminals` dealt round `sessions` sessions, one window each; the
    /// first terminal, in the first session, is attached and fed.
    pub(crate) fn spread(
        cols: u16,
        rows: u16,
        terminals: u32,
        sessions: u32,
        capabilities: ServerCapabilities,
    ) -> Self {
        Self::with_shape(Shape {
            size: (cols, rows),
            terminals,
            sessions,
            streamed: terminals,
            capabilities,
            home_only: false,
            checkpoint: None,
        })
    }

    /// `terminals` dealt round `sessions` sessions, as [`Self::spread`],
    /// on an organized server that streams only the home session's at the
    /// attach, as a real one does: another session's pane shows once the
    /// window asks for its stream and [`Self::serve`] answers.
    pub(crate) fn home_only(cols: u16, rows: u16, terminals: u32, sessions: u32) -> Self {
        Self::with_shape(Shape {
            size: (cols, rows),
            terminals,
            sessions,
            streamed: terminals,
            capabilities: organized(ServerCapabilities::new()),
            home_only: true,
            checkpoint: None,
        })
    }

    /// One frame of the server: what the window asked since the last call
    /// is read, each stream it asked for answered and bootstrapped `after`
    /// calls later (0: in this one), and each stream it let go of released
    /// at once. Call it once a frame, before the window's poll. What else
    /// the window sent (its input, its resizes) comes back, in order.
    pub(crate) fn serve(&self, after: u32) -> Vec<FrameKind> {
        let now = self.calls.get() + 1;
        self.calls.set(now);
        let mut other = Vec::new();
        for frame in decoded(&self.client) {
            let FrameKind::Command {
                request_id,
                command,
            } = frame
            else {
                other.push(frame);
                continue;
            };
            match command {
                Command::AttachResource { terminal_id, .. } => {
                    self.owed
                        .borrow_mut()
                        .push((now + after, request_id, terminal_id));
                }
                Command::DetachResource { .. } => answer_ok(&self.client, request_id),
                command => other.push(FrameKind::Command {
                    request_id,
                    command,
                }),
            }
        }
        let due: Vec<_> = {
            let mut owed = self.owed.borrow_mut();
            let (due, later) = owed.drain(..).partition(|(at, _, _)| *at <= now);
            *owed = later;
            due
        };
        for (_, request_id, id) in due {
            answer_ok(&self.client, request_id);
            let n = u64::from(id.local_id().unwrap_or_default());
            let stream = 1000 + u64::from(now) * 100 + n;
            let (cols, rows) = self.shape.size;
            bootstrap(
                &self.client,
                &id,
                [stream, n],
                (cols, rows),
                &screen(&id, rows),
            );
        }
        other
    }

    /// `terminals` in `budget`, the last with no first source yet: it opened
    /// after the attach (a server sends `ATTACH_READY` only once every
    /// attached terminal is ready), so only the inventory names it. Durable,
    /// like [`Self::durable`].
    pub(crate) fn pending(cols: u16, rows: u16, terminals: u32) -> Self {
        Self::with_shape(Shape {
            size: (cols, rows),
            terminals,
            sessions: 1,
            streamed: terminals - 1,
            capabilities: organized(ServerCapabilities::new()),
            home_only: false,
            checkpoint: None,
        })
    }

    fn with_shape(shape: Shape) -> Self {
        Self::with_shape_and_style(shape, PredictionStyle::Underline)
    }

    /// A terminal whose guesses look exactly like Rune's production connection,
    /// not the runtime's default underlined prediction.
    pub(crate) fn plain(cols: u16, rows: u16, terminals: u32) -> Self {
        Self::with_shape_and_style(
            Shape {
                size: (cols, rows),
                terminals,
                sessions: 1,
                streamed: terminals,
                capabilities: ServerCapabilities::new(),
                home_only: false,
                checkpoint: None,
            },
            PredictionStyle::Plain,
        )
    }

    fn with_shape_and_style(shape: Shape, prediction_style: PredictionStyle) -> Self {
        let client = Runtime::embedded(ControlOptions {
            attach: Some(AttachTarget::ByName("budget".into())),
            viewport: shape.size,
            // As much as the app asks for.
            scrollback_lines: 16_384,
            prediction_style,
            ..ControlOptions::default()
        });
        let ids = seed(&client, 1, 0, shape);
        let _ = client.take_outbound();
        let _ = client.take_events();
        let sources: Vec<_> = ids
            .iter()
            .take(shape.streamed as usize)
            .enumerate()
            .filter(|(index, _)| !shape.home_only || home(*index, shape.sessions))
            .map(|(_, id)| {
                client
                    .view_source(id, Some(&[1; 16]), 1)
                    .expect("original source")
            })
            .collect();
        let views = sources
            .iter()
            .map(|source| client.create_view(source).expect("a view"))
            .collect();
        Self {
            client: Arc::new(client),
            views,
            terminal: ids[0].clone(),
            sources,
            shape,
            server: Cell::new((1, 0)),
            seq: 0,
            owed: RefCell::new(Vec::new()),
            calls: Cell::new(0),
        }
    }

    /// Reconnect to incarnation `server` and attach again, streaming every
    /// terminal. A new incarnation deliberately reuses resource, stream and
    /// bootstrap ids, and is re-attached only by the session's exact durable
    /// authority and key. The same incarnation keeps its replicas, so like a
    /// real server it streams each terminal on a new stream for the new
    /// attach.
    pub(crate) fn replace_server(&self, server: u8) {
        let (previous, attaches) = self.server.get();
        let attaches = if previous == server { attaches + 1 } else { 0 };
        self.server.set((server, attaches));
        let shape = Shape {
            streamed: self.shape.terminals,
            ..self.shape
        };
        seed(&self.client, server, attaches, shape);
    }

    /// A test window connected to this replica, with its status and graph.
    pub(crate) fn window(&self) -> crate::desk::Desk {
        let mut desk = super::window();
        self.attach(&mut desk);
        desk.connection.status = self.client.status();
        desk.connection.topology = self.client.topology();
        desk
    }

    /// Give `desk` this server's client and its view sources.
    pub(crate) fn attach(&self, desk: &mut crate::desk::Desk) {
        desk.connection.client = Some(self.client.clone());
        desk.connection.seed_view_sources(&[1; 16], &self.sources);
    }

    /// [`Self::attach`], with the first terminal on screen alone.
    pub(crate) fn show(&self, desk: &mut crate::desk::Desk) {
        self.attach(desk);
        desk.connection.layout = Some(phux_client_core::layout::LayoutNode::Leaf(
            self.terminal.clone(),
        ));
        desk.connection.shown = Some(self.shown());
    }

    /// The first terminal, through its first view.
    pub(crate) fn shown(&self) -> crate::desk::Shown {
        crate::desk::Shown {
            resource: self.terminal.clone(),
            view: Some(self.views[0]),
        }
    }

    pub(crate) fn feed(&mut self, bytes: &str) {
        self.seq += 1;
        self.client
            .feed(output(&self.terminal, self.seq, bytes.as_bytes()))
            .expect("output");
    }
}

/// `capabilities` that also serve the organization replica.
pub(crate) fn organized(capabilities: ServerCapabilities) -> ServerCapabilities {
    let organization = ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]);
    let features_ext = capabilities.features_ext.as_wire() | organization.as_wire();
    capabilities.with_features_ext(ServerFeatureExtSet::from_wire(features_ext))
}

fn bootstrap(client: &Client, id: &ResourceId, ids: [u64; 2], size: (u16, u16), payload: &str) {
    for frame in bootstrap_frames(id, ids, size.into(), payload.as_bytes()) {
        client.feed(frame).expect("bootstrap");
    }
}

/// Whether the `index`th terminal is in the home session, as [`seed`] deals
/// them round `sessions` sessions.
fn home(index: usize, sessions: u32) -> bool {
    u32::try_from(index).is_ok_and(|index| index % sessions == 0)
}

fn answer_ok(client: &Client, request_id: u32) {
    let result = phux_protocol::wire::frame::CommandResult::Ok;
    client
        .feed(FrameKind::CommandResult { request_id, result })
        .expect("command result");
}

/// What a terminal [`Replica::serve`] streams shows: its id on every row.
fn screen(id: &ResourceId, rows: u16) -> String {
    (0..rows)
        .map(|row| format!("{id} {row:02} {FILL}"))
        .collect::<Vec<_>>()
        .join("\r\n")
}

fn session_name(n: u32) -> String {
    if n == 1 {
        "budget".to_owned()
    } else {
        format!("s{n}")
    }
}

fn decoded(client: &Client) -> Vec<FrameKind> {
    client
        .take_outbound()
        .iter()
        .map(|bytes| decode_one(bytes))
        .collect()
}

fn attach_id(frames: &[FrameKind]) -> Option<u32> {
    frames.iter().find_map(|frame| match frame {
        FrameKind::Attach { attach_id, .. } => Some(*attach_id),
        _ => None,
    })
}

/// Answer the connection's organization seed, if it asked: every session
/// `n` live under its durable key `[n; 16]` in [`DURABLE_AUTHORITY`].
fn seed_organization(client: &Client, queued: &[FrameKind], sessions: u32) {
    let Some(request_id) = queued.iter().find_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command: Command::GetOrganization { .. },
        } => Some(*request_id),
        _ => None,
    }) else {
        return;
    };
    let records = (1..=sessions)
        .map(|n| {
            let byte = u8::try_from(n).expect("a few sessions");
            let key = SessionKey::new([byte; 16]).expect("nonzero key");
            SessionRecord::new(key, session_name(n), Revision::new(1))
                .with_live(Some(SessionId::new(n)))
        })
        .collect();
    let authority = AuthorityId::new(DURABLE_AUTHORITY).expect("nonzero authority");
    let page = OrganizationPage::new(authority, Revision::new(1), 0).with_sessions(records);
    client
        .feed(phux_wire_fixtures::command_value(
            request_id,
            CommandValue::OrganizationPage(Box::new(page)),
        ))
        .expect("organization page");
}

/// HELLO, attach and bootstrap: `terminals` dealt round `sessions`
/// sessions, one window each, the first `streamed` of them fed. An organized
/// server gives each session a durable identity. Its
/// `attaches`th attach on one incarnation streams on fresh stream ids.
fn seed(client: &Client, server: u8, attaches: u64, shape: Shape) -> Vec<ResourceId> {
    let Shape {
        size: (cols, rows),
        terminals,
        sessions,
        streamed,
        capabilities,
        home_only,
        checkpoint,
    } = shape;
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    let mut hello = HelloOk::new(vec![server; 16], capabilities);
    if checkpoint.is_some() {
        hello = hello.profile_limits(paged::profile(), BootstrapLimits::default());
    }
    client.feed(hello.build()).expect("hello");
    let queued = decoded(client);
    seed_organization(client, &queued, sessions);
    // After a restart the exact-key attach waits for the organization seed.
    let attach_id = attach_id(&queued)
        .or_else(|| attach_id(&decoded(client)))
        .expect("attach request");
    let ids: Vec<_> = (1..=terminals).map(ResourceId::local).collect();
    let session_of = |index: usize| SessionId::new(u32::try_from(index).unwrap() % sessions + 1);
    let resources = ids
        .iter()
        .enumerate()
        .map(|(index, id)| {
            let session = session_of(index);
            ResourceInfo::new(id.clone(), WindowId::new(session.get()), cols, rows)
                .with_session(Some(session))
        })
        .collect();
    let (session, window) = (SessionId::new(1), WindowId::new(1));
    let names = (1..=sessions).map(|n| SessionInfo::new(SessionId::new(n), session_name(n)));
    let windows = (1..=sessions).map(|n| {
        WindowInfo::new(WindowId::new(n), SessionId::new(n), "shell")
            .with_active_resource(Some(ids[n as usize - 1].clone()))
    });
    let inventory = SessionSnapshot::new(session, window, ids[0].clone())
        .with_sessions(names.collect())
        .with_windows(windows.collect())
        .with_resources(resources);
    // The attach bootstraps every terminal it names: one opened since, with
    // no first source yet, is only in the inventory that follows it.
    let mut snapshot = inventory.clone();
    let opened_since = |index: usize| index >= streamed as usize && session_of(index) == session;
    let mut index = 0;
    snapshot.resources.retain(|_| {
        index += 1;
        !opened_since(index - 1)
    });
    let pending = snapshot.resources.len() != inventory.resources.len();
    client
        .feed(attached(attach_id, snapshot, 1))
        .expect("attached");
    let payload = (0..rows)
        .map(|row| format!("{row:02} {FILL}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    for (index, id) in ids.iter().take(streamed as usize).enumerate() {
        if home_only && !home(index, sessions) {
            continue;
        }
        let number = index as u64 + 1;
        let stream = number + attaches * u64::from(terminals);
        let ids = [stream, number];
        match checkpoint {
            Some(checkpoint) => checkpoint.bootstrap(client, id, ids, (cols, rows)),
            None => bootstrap(client, id, ids, (cols, rows), &payload),
        }
    }
    client
        .feed(FrameKind::AttachReady { attach_id })
        .expect("attach ready");
    if pending {
        let request_id = client
            .with_control(ControlPlane::refresh_topology)
            .expect("negotiated");
        client
            .feed(phux_wire_fixtures::command_value(
                request_id,
                CommandValue::State(inventory),
            ))
            .expect("inventory");
    }
    ids
}
