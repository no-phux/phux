//! What a 2.0 server that never ran takes over from the 1.x one beside it.
//!
//! The names, tabs, splits and folders of its terminals. Its programs are not
//! taken over: what may still run there was never started here. What 2.0 has
//! no creator for, or what is on another computer, is left out and counted.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bytes::Bytes;
use phux_core::block::{Block, BlockKey, Payload, Rows};
use phux_core::{LaunchSpec, ProcIdentity, SessionLifetime, TerminalLaunch};
use phux_resource::cwd_query::process_cwd;
use phux_resource::proc_query::is_there;
use serde::{Deserialize, Serialize};

use super::convert::{is_here, keep_in_tabs};
use super::preview::{Failure, Private, take};
use super::{Converted, LAUNCH, Old, Source, Standing, convert};
use crate::org_store::v2::Seed;

/// How much came along, and how much did not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Along {
    /// Sessions that came.
    pub sessions: usize,
    /// Tabs that came.
    pub tabs: usize,
    /// Terminals that came.
    pub panes: usize,
    /// Panes of other computers, which did not.
    pub elsewhere: usize,
    /// Documents, pages and programs without a terminal, which did not.
    pub others: usize,
}

/// A terminal that came along, as the 1.x server had it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Pane {
    /// Only a shell that waits for a person, as far as 1.x knew.
    pub is_shell: bool,
    /// What ran in it.
    pub proc: Option<ProcIdentity>,
}

/// For a 2.0 store that is yet to be made.
#[derive(Debug)]
pub struct Arrived {
    /// What it starts with.
    pub seed: Seed,
    /// How much that is.
    pub along: Along,
    /// Each terminal in it.
    pub panes: BTreeMap<BlockKey, Pane>,
}

/// A tab that 1.x has and a 2.0 server that began before it has not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newer {
    /// The name of its session in 1.x.
    pub session: String,
    /// Whether nothing of that session was there when the 2.0 server began, and
    /// this is its first tab.
    pub is_first: bool,
    /// The folder that its first terminal is in.
    pub folder: Option<PathBuf>,
}

impl Arrived {
    /// Its tabs that hold none of the `known` terminals.
    pub(crate) fn newer(&self, known: &BTreeMap<BlockKey, Pane>) -> Vec<Newer> {
        let rows = &self.seed.rows;
        let mut newer = Vec::new();
        for session in &rows.sessions {
            let tabs = session.tabs.iter();
            let tabs = tabs.filter_map(|key| rows.tabs.iter().find(|tab| tab.key == *key));
            let (old, new): (Vec<_>, Vec<_>) =
                tabs.partition(|tab| tab.layout.blocks().any(|block| known.contains_key(&block)));
            newer.extend(new.into_iter().enumerate().map(|(at, tab)| Newer {
                session: session.name.clone(),
                is_first: at == 0 && old.is_empty(),
                folder: tab.layout.blocks().next().and_then(|key| self.folder(key)),
            }));
        }
        newer
    }

    fn folder(&self, block: BlockKey) -> Option<PathBuf> {
        let LaunchSpec::Terminal(launch) = launch(self.seed.payloads.get(&block)?)? else {
            return None;
        };
        launch.last_cwd.or(launch.cwd)
    }
}

/// Read the 1.x store at `store` and leave it as it is.
///
/// # Errors
///
/// [`Failure`]: there is none, or it can't be used.
pub fn arrive(store: &Path, standing: &Standing) -> Result<Arrived, Failure> {
    let files = store.parent().unwrap_or(store);
    if !store.is_file() {
        return Err(Failure::NoStore(files.to_owned()));
    }
    let temp = std::env::temp_dir();
    let private = Private::create(&temp).map_err(|source| Failure::Io {
        doing: "making a private folder in",
        path: temp,
        source,
    })?;
    let copy = take::take(store, private.path(), "org")?.copy;
    let source = Source {
        what: "a phux 1.x server".to_owned(),
        files: files.to_owned(),
    };
    let converted = convert(&Old::read(&copy, source)?, standing)?;
    Ok(only_terminals(converted))
}

pub(in crate::migrate) fn only_terminals(converted: Converted) -> Arrived {
    let Seed {
        mut rows,
        mut payloads,
        migrated_from,
        ..
    } = converted.seed;
    let mut panes = BTreeMap::new();
    let mut along = Along::default();
    for block in &rows.blocks {
        let payload = payloads.get_mut(&block.key);
        let launch = payload.as_deref().and_then(launch);
        match (launch, payload) {
            _ if !is_here(block) => along.elsewhere += 1,
            (Some(LaunchSpec::Terminal(launch)), Some(payload)) => {
                panes.insert(block.key, pane(block, launch, payload));
            }
            // What an agent says of itself was never a tile.
            (Some(LaunchSpec::Agent(_)), _) => {}
            _ => along.others += 1,
        }
    }
    prune(&mut rows, &panes);
    payloads.retain(|block, _| panes.contains_key(block));
    for block in &mut rows.blocks {
        block.run = block.run.take().filter(|run| !run.state.may_be_running());
    }
    // Everyone has the intake, also who never put anything there.
    let holds = |key| rows.blocks.iter().any(|block| block.session == key);
    let counts = |key| key != rows.intake || holds(key);
    let sessions = rows.sessions.iter().map(|session| session.key);
    along.sessions = sessions.filter(|key| counts(*key)).count();
    along.tabs = rows.tabs.len();
    along.panes = panes.len();
    let seed = Seed {
        payloads,
        migrated_from,
        ..Seed::new(rows)
    };
    Arrived { seed, along, panes }
}

/// How 1.x started it, unless it is on another computer.
fn launch(payload: &Payload) -> Option<LaunchSpec> {
    let options = &payload.options;
    let is_known = *options.format == *LAUNCH;
    is_known.then(|| serde_json::from_slice(&options.bytes).ok())?
}

/// The terminal that `block` is. While it runs its folder is asked for: 1.x
/// writes that down only now and then.
fn pane(block: &Block, mut launch: TerminalLaunch, payload: &mut Payload) -> Pane {
    let run = block.run.as_deref();
    let run = run.filter(|run| run.state.may_be_running());
    let proc = run.and_then(|run| run.proc.as_deref().copied());
    let proc = proc.filter(is_there);
    let folder = proc.and_then(|proc| process_cwd(proc.pid.try_into().ok()?));
    let pane = Pane {
        is_shell: is_shell(&launch),
        proc,
    };
    if folder.is_some() {
        launch.last_cwd = folder;
        // A folder that is not text stays as 1.x had it.
        if let Ok(bytes) = serde_json::to_vec(&LaunchSpec::Terminal(launch)) {
            payload.options.bytes = Bytes::from(bytes);
        }
    }
    pane
}

/// Whether nothing says that more than a shell was in it. What its command
/// line is, its creator judges.
const fn is_shell(launch: &TerminalLaunch) -> bool {
    launch.restore.is_none() && launch.resume.is_none() && launch.program_resume.is_none()
}

/// Leave only the terminals in `panes`, and no tab without one. A session that
/// a person named stays, also with nothing in it.
fn prune(rows: &mut Rows, panes: &BTreeMap<BlockKey, Pane>) {
    keep_in_tabs(rows, |block| panes.contains_key(&block));
    rows.blocks.retain(|block| panes.contains_key(&block.key));
    rows.externals.clear();
    let held: BTreeSet<_> = rows.blocks.iter().map(|block| block.session).collect();
    rows.sessions.retain(|session| {
        session.lifetime == SessionLifetime::Persistent || held.contains(&session.key)
    });
}
