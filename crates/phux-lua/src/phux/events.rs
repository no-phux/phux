//! Following phux's events for `rex.on`.
//!
//! Each `listen` starts a thread with its own runtime and connections: one
//! follows the server-wide watch stream, and a one-second poll reads each
//! listened Terminal's foreground process, since phux has no event for a
//! change of it. A newer `listen`, or dropping the host, retires the
//! thread at its next tick; a lost server is redialled every second.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use phux_client::agent_meta::{RESOURCE_PANE_OCCUPANT_KEY, parse_pane_occupant};
use phux_client::attach::connection::Connection;
use phux_client::layout_ops::LayoutOps;
use phux_client::watch::{FleetSubscription, WatchEvent, WatchItem};
use phux_protocol::ids::{ResourceId, SessionKey};
use phux_protocol::wire::frame::{AgentEvent, ArrangementOwner, Scope};
use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};
use serde_json::json;

use crate::host::{ApiError, EventSink, HostEvent, Listen};

use super::{errors, ids, view};

mod translate;

use translate::{Filter, Windows, event, translate, window_events};

/// How often the foreground process is read, and a lost server redialled.
const TICK: Duration = Duration::from_secs(1);
/// How long `listen` waits for the first subscription.
const READY_WAIT: Duration = Duration::from_secs(5);

/// Starts and retires event threads.
#[derive(Debug, Default)]
pub(super) struct Listener {
    generation: Arc<AtomicU64>,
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
        let mine = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let live = Live {
            current: Arc::clone(&self.generation),
            mine,
        };
        let socket = socket.to_path_buf();
        let filter = Filter::new(listen);
        let (ready, subscribed) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("phux-lua-events".to_owned())
            .spawn(move || follow(&socket, &filter, &sink, &live, &ready))
            .map_err(|error| errors::internal(format!("starting the event thread: {error}")))?;
        let _ = subscribed.recv_timeout(READY_WAIT);
        Ok(())
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
}

/// Whether a thread's subscription is still the latest.
struct Live {
    current: Arc<AtomicU64>,
    mine: u64,
}

impl Live {
    fn is_current(&self) -> bool {
        self.current.load(Ordering::SeqCst) == self.mine
    }
}

/// Why a subscription ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// The script is gone or a newer `listen` replaced this one.
    Stop,
    /// The server went away; dial again.
    Retry,
}

fn follow(socket: &Path, filter: &Filter, sink: &EventSink, live: &Live, ready: &Sender<()>) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, async {
        while live.is_current() {
            if run(socket, filter, sink, live, ready).await == End::Stop {
                return;
            }
            tokio::time::sleep(TICK).await;
        }
    });
}

/// One connection's worth of following.
async fn run(
    socket: &Path,
    filter: &Filter,
    sink: &EventSink,
    live: &Live,
    ready: &Sender<()>,
) -> End {
    let Ok(fleet) = phux_client::watch::subscribe_fleet(socket).await else {
        return End::Retry;
    };
    let mut lookup = Lookup::new(socket);
    lookup.prime().await;
    let _ = ready.send(());
    let ended = Rc::new(Cell::new(None));
    let watch = tokio::task::spawn_local(watch(
        fleet,
        lookup,
        (filter.clone(), sink.clone()),
        Rc::clone(&ended),
    ));
    let end = poll(socket, filter, sink, live, &ended).await;
    watch.abort();
    end
}

/// Forwards the watch stream until the script is gone or the stream ends.
async fn watch(
    mut fleet: FleetSubscription,
    mut lookup: Lookup,
    (filter, sink): (Filter, EventSink),
    ended: Rc<Cell<Option<End>>>,
) {
    loop {
        let item = fleet.recv_item().await;
        let Ok(Some(item)) = item else {
            ended.set(Some(End::Retry));
            return;
        };
        let WatchItem::Event(event) = item else {
            continue;
        };
        for event in lookup.events(&event).await {
            if filter.admits(&event) && !sink.send(event) {
                ended.set(Some(End::Stop));
                return;
            }
        }
    }
}

/// Reads foreground processes every tick until something ends this run.
async fn poll(
    socket: &Path,
    filter: &Filter,
    sink: &EventSink,
    live: &Live,
    ended: &Cell<Option<End>>,
) -> End {
    let mut processes = Processes::new(socket);
    let mut tick = tokio::time::interval(TICK);
    loop {
        tick.tick().await;
        if !live.is_current() {
            return End::Stop;
        }
        if let Some(end) = ended.get() {
            return end;
        }
        let Some(events) = processes.changes(filter).await else {
            return End::Retry;
        };
        if events.into_iter().any(|event| !sink.send(event)) {
            return End::Stop;
        }
    }
}

/// The last foreground process seen in each Terminal.
struct Processes {
    socket: PathBuf,
    conn: Option<Connection>,
    last: HashMap<ResourceId, String>,
}

impl Processes {
    fn new(socket: &Path) -> Self {
        Self {
            socket: socket.to_path_buf(),
            conn: None,
            last: HashMap::new(),
        }
    }

    /// `terminal.process_changed` for each listened Terminal whose
    /// foreground process changed since the last tick; `None` when the
    /// server can't be read.
    async fn changes(&mut self, filter: &Filter) -> Option<Vec<HostEvent>> {
        if self.conn.is_none() {
            self.conn = Some(Connection::connect(&self.socket).await.ok()?);
        }
        let conn = self.conn.as_mut()?;
        let Ok(state) = phux_client::state::get_state_on(conn).await else {
            self.conn = None;
            return None;
        };
        let snapshot = state.into_snapshot_ignoring_degradation();
        let mut out = Vec::new();
        for session in &snapshot.sessions {
            let session_id = ids::session_id(session);
            if !filter.hears(Some(&session_id)) {
                continue;
            }
            for info in view::session_blocks(&snapshot, session) {
                let Some(name) = foreground(conn, &info.id).await else {
                    continue;
                };
                let previous = self.last.insert(info.id.clone(), name.clone());
                if previous.is_some_and(|previous| previous != name) {
                    out.push(event(
                        "terminal.process_changed",
                        Some(session_id.clone()),
                        Some(ids::block_id(&info.id)),
                        json!({ "foreground": { "name": name } }),
                    ));
                }
            }
        }
        Some(out)
    }
}

/// A Terminal's foreground process name, from phux's occupant record.
async fn foreground(conn: &mut Connection, id: &ResourceId) -> Option<String> {
    let reply = conn
        .request_metadata(
            1,
            Scope::Resource(id.clone()),
            RESOURCE_PANE_OCCUPANT_KEY.to_owned(),
        )
        .await
        .ok()?;
    let bytes = reply.into_parts().0.ok()??;
    parse_pane_occupant(&bytes).map(|occupant| occupant.foreground)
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
        for session in &snapshot.sessions {
            let id = ids::session_id(session);
            for info in view::session_blocks(&snapshot, session) {
                self.sessions.insert(info.id.clone(), id.clone());
            }
        }
        Some(snapshot)
    }

    /// Notes every session's windows, so later changes can be told apart.
    async fn prime(&mut self) {
        let Some(snapshot) = self.refresh().await else {
            return;
        };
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
    async fn events(&mut self, watched: &WatchEvent) -> Vec<HostEvent> {
        let block = watched.terminal.as_ref().map(ids::block_id);
        let session = match &watched.terminal {
            Some(terminal) => self.session_of(terminal).await,
            None => None,
        };
        let mut out = translate(&watched.event, block.as_deref(), session.as_deref());
        if let AgentEvent::ArrangementChanged {
            owner: ArrangementOwner::Session(key),
            ..
        } = &watched.event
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
