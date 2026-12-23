//! The composer's agent and model pickers: upstream's own
//! (`opencode_pickers`), on the catalog the session's OpenCode server
//! offers (`live::catalog`) and what that server says the session runs
//! with.
//!
//! A pick is kept for its session and rides on the next prompt, which
//! switches the session's agent and model before OpenCode takes it
//! (`Server::send`). Once the server runs with the pick, the pick goes, so
//! the session follows changes made anywhere else.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use opencode_kit::model::{ModelRef, SessionInfo};
use opencode_pickers::{DRAFT, Effort, ModelAction, PickerHost, Pickers, Selection, same_model};
use phux_protocol::ids::ResourceId;
use rune::{TextEdit, Tx};
use serde_json::Value;

use crate::desk::Desk;
use crate::features::opencode::live::catalog::Catalog;

/// What a session runs with, as its server last said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Running {
    agent: String,
    model: ModelRef,
    directory: String,
}

/// A catalog's place: the connection's URL, its connection generation, and the
/// session's directory. Keying by generation refreshes catalogs across service
/// restarts or credential rotations on the same URL.
type Place = (String, u64, String);

/// How often a catalog that came incomplete is read again by itself, and
/// how long after it landed. Opening a picker reads it again at once.
const RETRIES: u32 = 5;
const RETRY_AFTER: Duration = Duration::from_secs(3);
/// How long a complete catalog stays fresh before opening a picker refreshes it.
const STALE_CATALOG: Duration = Duration::from_secs(60);

/// The pickers, the catalogs they list, and the picks on their way.
#[derive(Default)]
pub(in crate::features::opencode) struct Picks {
    pub(in crate::features::opencode) model_visit: u64,
    pub(in crate::features::opencode) pickers: Pickers,
    /// Server-advertised slash commands for the currently loaded catalog.
    commands: Vec<super::slash::ServerCommand>,
    running: HashMap<String, Running>,
    /// Catalogs read, by where, paired with when they landed.
    catalogs: HashMap<Place, (Catalog, Instant)>,
    /// The catalog the pickers list now.
    loaded: Option<Place>,
    /// For each catalog that came incomplete: how many times it was read,
    /// and when the last read landed.
    incomplete: HashMap<Place, (u32, Instant)>,
    /// The pick each prompt carried, by message id, until OpenCode takes
    /// the prompt.
    sent: HashMap<String, (String, Arc<Selection>)>,
}

impl std::fmt::Debug for Picks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picks")
            .field("running", &self.running.len())
            .field("catalogs", &self.catalogs.len())
            .field("loaded", &self.loaded)
            .field("incomplete", &self.incomplete)
            .finish_non_exhaustive()
    }
}

impl Picks {
    /// Server-advertised slash commands loaded for the active session's catalog.
    pub(in crate::features::opencode) fn commands(&self) -> &[super::slash::ServerCommand] {
        &self.commands
    }

    /// Directory reported by OpenCode for `session`, if known.
    pub(in crate::features::opencode) fn directory(&self, session: &str) -> Option<&str> {
        self.running
            .get(session)
            .map(|r| r.directory.as_str())
            .filter(|dir| !dir.is_empty())
    }

    /// Drop cached catalog(s) when `command.updated` / `agent.updated` /
    /// `model.updated` / `provider.updated` arrives so the next poll refreshes.
    pub(in crate::features::opencode) fn invalidate_catalog(&mut self, directory: Option<&str>) {
        if let Some(dir) = directory.filter(|d| !d.is_empty()) {
            self.catalogs.retain(|(_, _, d), _| d != dir);
            self.incomplete.retain(|(_, _, d), _| d != dir);
        } else {
            self.catalogs.clear();
            self.incomplete.clear();
        }
    }

    /// A session's info: what it runs with and where.
    pub(in crate::features::opencode) fn info(&mut self, info: &SessionInfo) -> bool {
        let running = Running {
            agent: info.agent.to_string(),
            model: info.model.as_deref().cloned().unwrap_or_default(),
            directory: info.directory.to_string(),
        };
        let changed = self.running.get(info.id.as_str()) != Some(&running);
        self.running.insert(info.id.to_string(), running);
        self.landed(&info.id);
        changed
    }

    /// `session.agent.selected` or `session.model.selected`: the session
    /// runs with something new. True when it was this kind of news.
    pub(in crate::features::opencode) fn selected(&mut self, ty: &str, data: &Value) -> bool {
        let Some(session) = data["sessionID"].as_str() else {
            return false;
        };
        let running = self.running.entry(session.to_owned()).or_default();
        match ty {
            "session.agent.selected" => {
                data["agent"]
                    .as_str()
                    .unwrap_or_default()
                    .clone_into(&mut running.agent);
            }
            "session.model.selected" => running.model = ModelRef::parse(&data["model"]),
            _ => return false,
        }
        self.landed(session);
        true
    }

    /// The server runs `session` with what it was picked for: the pick goes.
    fn landed(&mut self, session: &str) {
        let Some(running) = self.running.get(session) else {
            return;
        };
        let pk = &mut self.pickers;
        if !running.model.id.is_empty() {
            pk.clear_switched(session);
        }
        let agent = pk.effective_agent(&running.agent, true).to_owned();
        let held = pk.selections.get(session).cloned();
        let landed = held.is_some_and(|held| {
            let held = pk.resolve_selection(held);
            held.agent == agent && same_model(&held.model, &running.model)
        });
        if landed {
            pk.selections.remove(session);
        }
    }

    /// Prompt `id` goes to `session` with `agent` and `model`: the pick it
    /// carries goes once OpenCode takes it.
    pub(in crate::features::opencode) fn send(
        &mut self,
        id: &str,
        session: &str,
        agent: Option<&str>,
        model: Option<&ModelRef>,
    ) {
        let pk = &mut self.pickers;
        if let Some(pick) = pk.selections.submitted(session, agent, model) {
            self.sent.insert(id.to_owned(), (session.to_owned(), pick));
        }
        if let Some(model) = model {
            pk.note_switched(session, model.clone());
        }
    }

    /// OpenCode took prompt `id`: the session runs with its pick.
    pub(in crate::features::opencode) fn accepted(&mut self, id: &str) {
        if let Some((session, pick)) = self.sent.remove(id) {
            self.pickers.selections.admitted(&session, &pick);
        }
    }

    /// Prompt `id` didn't go: its pick stays for the next try.
    pub(in crate::features::opencode) fn failed(&mut self, id: &str) {
        self.sent.remove(id);
    }

    /// A catalog the connection to `url` (at `generation`) read.
    pub(in crate::features::opencode) fn landed_catalog(
        &mut self,
        url: String,
        generation: u64,
        catalog: Catalog,
    ) {
        let now = Instant::now();
        let directory = catalog.directory.clone();
        // Prune retired generations for the same `(url, directory)` so maps
        // stay bounded across reconnects and credential rotations.
        self.catalogs
            .retain(|(u, g, d), _| !(u == &url && d == &directory && *g < generation));
        self.incomplete
            .retain(|(u, g, d), _| !(u == &url && d == &directory && *g < generation));
        let place = (url, generation, directory);
        if catalog.complete() {
            self.incomplete.remove(&place);
        } else {
            let reads = self.incomplete.get(&place).map_or(0, |(n, _)| *n);
            self.incomplete.insert(place.clone(), (reads + 1, now));
        }
        let shown = self.loaded.as_ref() == Some(&place);
        self.catalogs.insert(place, (catalog, now));
        if shown {
            self.loaded = None;
        }
    }

    /// The pickers list the catalog for `session` on the connection to
    /// `url` at `generation`, once it has been read. The directory to read it
    /// for when it hasn't been, when incomplete and `again` or a retry is due,
    /// or when `again` and the cached catalog is stale.
    pub(in crate::features::opencode) fn show(
        &mut self,
        url: &str,
        generation: u64,
        session: &str,
        again: bool,
    ) -> Option<String> {
        let directory = self.running.get(session)?.directory.clone();
        let place = (url.to_owned(), generation, directory);
        let Some((catalog, landed_at)) = self.catalogs.get(&place) else {
            if self.loaded.as_ref().is_some_and(|cur| cur != &place) {
                clear_lists(&mut self.pickers, &mut self.commands);
                self.loaded = None;
            }
            return Some(place.2);
        };
        let due = self.retry_in(&place) == Some(Duration::ZERO);
        let stale = again && landed_at.elapsed() >= STALE_CATALOG;
        let reread = ((again || due) && !catalog.complete()) || stale;
        if self.loaded.as_ref() != Some(&place) {
            clear_lists(&mut self.pickers, &mut self.commands);
            load(&mut self.pickers, &mut self.commands, catalog);
            self.loaded = Some(place.clone());
        }
        reread.then_some(place.2)
    }

    /// How long until the incomplete catalog at `place` is read again by
    /// itself; `None` when it won't be.
    fn retry_in(&self, place: &Place) -> Option<Duration> {
        let (reads, at) = self.incomplete.get(place)?;
        (*reads <= RETRIES).then(|| RETRY_AFTER.saturating_sub(at.elapsed()))
    }

    /// How long until the catalog the pickers list is read again by itself.
    pub(in crate::features::opencode) fn next_retry(&self) -> Option<Duration> {
        self.retry_in(self.loaded.as_ref()?)
    }

    /// What `session` runs with, as its server last said.
    fn running(&self, session: &str) -> Option<Selection> {
        let running = self.running.get(session)?;
        Some(Selection {
            model: running.model.clone(),
            agent: running.agent.clone(),
            effort: Effort::Chosen,
        })
    }
}

/// Clear catalog-derived provider/model/agent/command lists when switching
/// places so stale entries from a previous endpoint or generation cannot leak
/// into the next prompt, while preserving per-session user selections.
fn clear_lists(pk: &mut Pickers, commands: &mut Vec<super::slash::ServerCommand>) {
    let empty = Value::Array(Vec::new());
    pk.load_providers(&empty);
    pk.load_models(&empty);
    pk.load_agents(&empty);
    pk.load_config(&Value::Object(serde_json::Map::new()));
    commands.clear();
}

/// `catalog` into the pickers' and slash menu's lists: the providers first, so
/// the models' groups take their names.
fn load(pk: &mut Pickers, commands: &mut Vec<super::slash::ServerCommand>, catalog: &Catalog) {
    if let Some(providers) = &catalog.providers {
        pk.load_providers(providers);
    }
    if let Some(models) = &catalog.models {
        pk.load_models(models);
    }
    if let Some(agents) = &catalog.agents {
        pk.load_agents(agents);
    }
    if let Some(config) = &catalog.config {
        pk.load_config(config);
    }
    if let Some(listed) = &catalog.commands {
        *commands = super::slash::parse_catalog(listed);
    }
}

/// Each poll: the pickers and slash menu list the catalog for the pane in
/// front, read once its session says where it runs, and again a few times while
/// it comes back incomplete (a server that has only just started may not
/// answer in time). True when anything was read in.
pub(in crate::features::opencode) fn sync(desk: &mut Desk, tx: &mut Tx) -> bool {
    let oc = &mut desk.features.opencode;
    let mut changed = false;
    for (url, generation, catalog) in oc.live.catalogs() {
        oc.compose.picks.landed_catalog(url, generation, catalog);
        changed = true;
    }
    changed |= read_for_front(desk, false);
    if super::writable_front(desk).is_some()
        && let Some(wait) = desk.features.opencode.compose.picks.next_retry()
    {
        tx.wake_after(wait.max(Duration::from_millis(100)));
    }
    changed
}

/// The pane that wrote is gone: so is its picker. True when one closed.
pub(in crate::features::opencode) fn close_stray(desk: &mut Desk, writes: bool) -> bool {
    if writes || desk.pickers().open().is_none() {
        return false;
    }
    desk.close_picker(false);
    true
}

/// Read the pane in front's catalog when it hasn't been, or, when
/// `again`, when the last read came incomplete. True when the pickers'
/// lists changed.
fn read_for_front(desk: &mut Desk, again: bool) -> bool {
    let Some(front) = super::writable_front(desk).cloned() else {
        return false;
    };
    let oc = &mut desk.features.opencode;
    let Some(session) = oc.active.clone() else {
        return false;
    };
    let Some(url) = oc.live.url(&front).map(str::to_owned) else {
        return false;
    };
    let Some(generation) = oc.live.conn_generation(&front) else {
        return false;
    };
    let before = oc.compose.picks.loaded.clone();
    if let Some(directory) = oc.compose.picks.show(&url, generation, &session, again) {
        read(desk, &front, &directory);
    }
    desk.features.opencode.compose.picks.loaded != before
}

fn read(desk: &mut Desk, front: &ResourceId, directory: &str) {
    desk.features.opencode.live.read_catalog(front, directory);
}

impl PickerHost for Desk {
    fn knobs(&self) -> &rune_knobs::Knobs {
        &self.features.opencode.knobs
    }

    fn composer_edit_mut(&mut self) -> &mut TextEdit {
        session_view::composer::ComposerHost::composer_edit_mut(self)
    }

    fn pickers(&self) -> &Pickers {
        &self.features.opencode.compose.picks.pickers
    }

    fn pickers_mut(&mut self) -> &mut Pickers {
        &mut self.features.opencode.compose.picks.pickers
    }

    fn picker_scope(&self) -> String {
        self.features
            .opencode
            .active
            .clone()
            .unwrap_or_else(|| DRAFT.to_owned())
    }

    fn picker_running(&self) -> Option<Selection> {
        let session = self.features.opencode.active.as_deref()?;
        self.features.opencode.compose.picks.running(session)
    }

    fn picker_fallback_model(&self) -> Option<ModelRef> {
        self.pickers().fallback_model()
    }

    /// Connecting providers and managing the list stay in OpenCode itself.
    fn picker_model_actions(&self) -> Vec<ModelAction> {
        Vec::new()
    }

    fn picker_model_opening(&mut self, _tx: &mut Tx) {
        self.features.opencode.compose.picks.model_visit += 1;
        read_for_front(self, true);
    }

    fn picker_agent_opening(&mut self, _tx: &mut Tx) {
        read_for_front(self, true);
    }
}
