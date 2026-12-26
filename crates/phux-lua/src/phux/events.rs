//! Following phux's events for `rex.on`.
//!
//! Each `listen` follows lifecycle events and pane occupant metadata. A new
//! listener or a dropped host cancels the old stream, including an idle read.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

use phux_client::agent_meta::{RESOURCE_PANE_OCCUPANT_KEY, parse_pane_occupant};
use phux_client::attach::AttachError;
use phux_client::attach::connection::Connection;
use phux_client::layout_ops::LayoutOps;
use phux_protocol::ids::{ResourceId, ResourceKind, SessionKey};
use phux_protocol::wire::frame::{AgentEvent, ArrangementOwner, FrameKind, Scope};
use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};
use serde_json::json;
use tokio::sync::oneshot;

use crate::host::{ApiError, EventSink, HostEvent, Listen};

use super::{errors, ids, view};

mod translate;

use crate::rex::events::{Filter, event};
use translate::{Windows, translate, window_events};

/// Delay before redialling a lost server.
const RETRY: Duration = Duration::from_secs(1);
/// How long `listen` waits for the first subscription.
const READY_WAIT: Duration = Duration::from_secs(5);

/// Starts and retires event threads.
#[derive(Debug, Default)]
pub(super) struct Listener {
    cancel: RefCell<Option<oneshot::Sender<()>>>,
}

impl Listener {
    /// Follows `listen`'s sessions into `sink`, replacing any earlier
    /// subscription. Returns once the server is following, so no event
    /// after the call is missed, or after [`READY_WAIT`] without a server.
    pub(super) fn start(
        &self,
        socket: &Path,
        listen: &Listen,
        sink: EventSink,
    ) -> Result<(), ApiError> {
        let (cancel, cancelled) = oneshot::channel();
        let socket = socket.to_path_buf();
        let filter = Filter::new(listen);
        let (ready, subscribed) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("phux-lua-events".to_owned())
            .spawn(move || follow(&socket, &filter, &sink, &ready, cancelled))
            .map_err(|error| errors::internal(format!("starting the event thread: {error}")))?;
        self.cancel.replace(Some(cancel));
        let _ = subscribed.recv_timeout(READY_WAIT);
        Ok(())
    }
}

fn follow(
    socket: &Path,
    filter: &Filter,
    sink: &EventSink,
    ready: &Sender<()>,
    cancelled: oneshot::Receiver<()>,
) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    runtime.block_on(async {
        tokio::select! {
            _ = cancelled => {}
            () = async {
                while watch(socket, filter, sink, ready).await.is_err() {
                    tokio::time::sleep(RETRY).await;
                }
            } => {}
        }
    });
}

/// Follow lifecycle and occupant changes on one ordered connection. Subscribe
/// before enumerating so spawns during the state read also enter the stream.
async fn watch(
    socket: &Path,
    filter: &Filter,
    sink: &EventSink,
    ready_signal: &Sender<()>,
) -> Result<(), AttachError> {
    let mut stream = Connection::connect(socket).await?;
    let (view, interleaved) = phux_client::watch::subscribe_server_on(&mut stream, None).await?;
    let snapshot = view.into_snapshot_ignoring_degradation();
    let mut lookup = Lookup::new(socket);
    lookup.prime(&snapshot).await;
    let mut pending = VecDeque::from(interleaved);
    let mut occupants = Occupants::default();
    occupants
        .prime(&mut stream, &snapshot, &mut pending)
        .await?;
    let _ = ready_signal.send(());
    loop {
        let frame = match pending.pop_front() {
            Some(frame) => frame,
            None => stream.recv().await?,
        };
        let events = match frame {
            FrameKind::Event {
                terminal,
                event: agent,
                ..
            } => {
                let block = occupants
                    .lifecycle(&mut stream, terminal.as_ref(), &agent)
                    .await?;
                lookup.events(&agent, block).await
            }
            FrameKind::MetadataChanged {
                scope: Scope::Resource(id),
                key,
                value,
                ..
            } if key == RESOURCE_PANE_OCCUPANT_KEY => {
                let Some(name) = occupants.change(&id, value.as_deref()) else {
                    continue;
                };
                let Some(session) = lookup.session_of(&id).await else {
                    continue;
                };
                vec![event(
                    "terminal.process_changed",
                    Some(session),
                    Some(ids::block_id(&id)),
                    json!({ "foreground": { "name": name } }),
                )]
            }
            _ => continue,
        };
        for event in events {
            if filter.admits(&event) && !sink.send(event) {
                return Ok(());
            }
        }
    }
}

#[derive(Default)]
struct Occupants {
    names: HashMap<ResourceId, Option<String>>,
}

impl Occupants {
    async fn prime(
        &mut self,
        stream: &mut Connection,
        snapshot: &SessionSnapshot,
        pending: &mut VecDeque<FrameKind>,
    ) -> Result<(), AttachError> {
        for resource in snapshot
            .resources
            .iter()
            .filter(|info| info.kind == ResourceKind::Terminal)
        {
            let id = &resource.id;
            self.subscribe(stream, id).await?;
            let (answer, frames) = stream
                .request_metadata(
                    1,
                    Scope::Resource(id.clone()),
                    RESOURCE_PANE_OCCUPANT_KEY.to_owned(),
                )
                .await?
                .into_parts();
            pending.extend(frames);
            // This level supersedes occupant frames that precede its reply.
            // Keep lifecycle and other events in arrival order.
            pending.retain(|frame| {
                !matches!(frame,
                FrameKind::MetadataChanged { scope: Scope::Resource(pane), key, .. }
                    if pane == id && key == RESOURCE_PANE_OCCUPANT_KEY)
            });
            let initial = answer
                .ok()
                .flatten()
                .as_deref()
                .and_then(parse_pane_occupant);
            self.names
                .insert(id.clone(), initial.map(|record| record.foreground));
        }
        Ok(())
    }

    async fn subscribe(
        &mut self,
        stream: &mut Connection,
        id: &ResourceId,
    ) -> Result<(), AttachError> {
        if let std::collections::hash_map::Entry::Vacant(entry) = self.names.entry(id.clone()) {
            stream
                .send(&FrameKind::SubscribeMetadata {
                    scope: Scope::Resource(id.clone()),
                    key: RESOURCE_PANE_OCCUPANT_KEY.to_owned(),
                })
                .await?;
            entry.insert(None);
        }
        Ok(())
    }

    /// Only a tracked Terminal is a Rex block. Close events carry no kind,
    /// so consult the subscription before forgetting the resource.
    async fn lifecycle<'a>(
        &mut self,
        stream: &mut Connection,
        terminal: Option<&'a ResourceId>,
        agent: &AgentEvent,
    ) -> Result<Option<&'a ResourceId>, AttachError> {
        let Some(id) = terminal else { return Ok(None) };
        match agent {
            AgentEvent::ResourceSpawned {
                kind: ResourceKind::Terminal,
                ..
            } => {
                self.subscribe(stream, id).await?;
            }
            AgentEvent::ResourceClosed { .. } => {
                return Ok(self.names.remove(id).map(|_| id));
            }
            _ => {}
        }
        Ok(self.names.contains_key(id).then_some(id))
    }

    fn change(&mut self, id: &ResourceId, bytes: Option<&[u8]>) -> Option<String> {
        let last = self.names.get_mut(id)?;
        let name = parse_pane_occupant(bytes?)?.foreground;
        let previous = last.replace(name.clone())?;
        (previous != name).then_some(name)
    }
}

/// What the watch stream's events need looked up: the session of each
/// Terminal, and each session's windows.
struct Lookup {
    socket: PathBuf,
    conn: Option<Connection>,
    sessions: HashMap<ResourceId, String>,
    windows: HashMap<String, Windows>,
}

impl Lookup {
    fn new(socket: &Path) -> Self {
        Self {
            socket: socket.to_path_buf(),
            conn: None,
            sessions: HashMap::new(),
            windows: HashMap::new(),
        }
    }

    async fn conn(&mut self) -> Option<&mut Connection> {
        if self.conn.is_none() {
            self.conn = Some(Connection::connect(&self.socket).await.ok()?);
        }
        self.conn.as_mut()
    }

    /// The server's state, noting which session holds each Terminal.
    async fn refresh(&mut self) -> Option<SessionSnapshot> {
        let state = phux_client::state::get_state_on(self.conn().await?).await;
        let Ok(state) = state else {
            self.conn = None;
            return None;
        };
        let snapshot = state.into_snapshot_ignoring_degradation();
        self.note_sessions(&snapshot);
        Some(snapshot)
    }

    fn note_sessions(&mut self, snapshot: &SessionSnapshot) {
        self.sessions.clear();
        for session in &snapshot.sessions {
            let id = ids::session_id(session);
            for info in view::session_blocks(snapshot, session) {
                self.sessions.insert(info.id.clone(), id.clone());
            }
        }
    }

    /// Notes every session's windows, so later changes can be told apart.
    async fn prime(&mut self, snapshot: &SessionSnapshot) {
        self.note_sessions(snapshot);
        for session in &snapshot.sessions {
            if let Some(windows) = self.read_windows(session).await {
                self.windows.insert(ids::session_id(session), windows);
            }
        }
    }

    async fn read_windows(&mut self, session: &SessionInfo) -> Option<Windows> {
        let conn = self.conn().await?;
        let doc = LayoutOps::new(conn, session.id, 0x7100).read().await.ok()?;
        Some(
            doc.groups
                .iter()
                .map(|group| (group.id, view::window_label(group)))
                .collect(),
        )
    }

    /// The session that holds `terminal`, read again when unknown.
    async fn session_of(&mut self, terminal: &ResourceId) -> Option<String> {
        if !self.sessions.contains_key(terminal) {
            self.refresh().await;
        }
        self.sessions.get(terminal).cloned()
    }

    /// The Rex events one watch event means.
    async fn events(
        &mut self,
        watched: &AgentEvent,
        terminal: Option<&ResourceId>,
    ) -> Vec<HostEvent> {
        let block = terminal.map(ids::block_id);
        let session = match terminal {
            Some(terminal) => self.session_of(terminal).await,
            None => None,
        };
        let mut out = translate(watched, block.as_deref(), session.as_deref());
        if let AgentEvent::ArrangementChanged {
            owner: ArrangementOwner::Session(key),
            ..
        } = watched
        {
            out.extend(self.window_changes(key).await);
        }
        out
    }

    /// Window events for a change to session `key`'s arrangement.
    async fn window_changes(&mut self, key: &SessionKey) -> Vec<HostEvent> {
        let Some(snapshot) = self.refresh().await else {
            return Vec::new();
        };
        let Some(session) = snapshot
            .sessions
            .iter()
            .find(|session| session.key == Some(*key))
        else {
            return Vec::new();
        };
        let Some(new) = self.read_windows(session).await else {
            return Vec::new();
        };
        let id = ids::session_id(session);
        let old = self
            .windows
            .insert(id.clone(), new.clone())
            .unwrap_or_default();
        window_events(&id, &ids::session_token(session), &old, &new)
    }
}
