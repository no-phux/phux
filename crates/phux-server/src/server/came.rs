//! What came along from the 1.x server when this one began.
//!
//! The first start of the server on the usual socket reads the 1.x store,
//! which stays as it is, and begins with its sessions. That happens once: from
//! then on there is a 2.0 store, also when everything in it was closed.
//!
//! Its programs stay in the old server. A shell is only where a person types,
//! so each begins anew in its folder. Anything else waits for a person: it may
//! still run there, and an agent's conversation would then be open twice.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use futures_util::future::join4;
use phux_config::socket::LINE_ONE_SOCKET;
use phux_config::{instance, loader};
use phux_core::Stamp;
use phux_core::block::BlockKey;
use phux_resource::creator::Review;
use phux_resource::proc_query::is_there;
use serde::{Deserialize, Serialize};

use super::Error;
use super::again::{self, Ended, Over};
use super::before::Left;
use super::copies::restore;
use super::host::{Host, Server};
use super::makers::{self, COMES_WITHIN};
use super::old::names;
use super::place::{STORE, dir_of, is_usual};
use crate::atomic::write_atomic;
use crate::migrate::preview::{Failure, standing};
use crate::migrate::{self, Along, Arrived, Newer, Pane, arrive};
use crate::org_store::store_in;
use crate::org_store::v2::Store;
use crate::state::now_stamp;

pub(super) const FILE: &str = "came-along.json";

/// How long it may take. Whoever started this server waits six seconds for it.
const WITHIN: Duration = Duration::from_secs(4);
/// The same when a person asked for it and waits.
const ASKED: Duration = Duration::from_secs(60);

/// The same for words that wait for it, which are said without it then.
const SAID: Duration = Duration::from_secs(1);

/// How often it is looked whether a program in the old server has ended.
const LOOK: Duration = Duration::from_secs(5);

const STILL_THERE: &str =
    "It still runs in the old phux server, so starting it here runs it twice.";

/// What came along. It is kept beside the store.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Came {
    /// How much came.
    pub along: Along,
    /// Why nothing did, though there was something.
    pub why: Option<String>,
    /// Whether a person was told.
    pub is_said: bool,
    panes: BTreeMap<BlockKey, Pane>,
}

impl Came {
    /// What came to the server on `socket`, if there was anything.
    #[must_use]
    pub fn to(socket: &Path) -> Option<Self> {
        Self::read(&dir_of(socket).ok()?)
    }

    pub(super) fn read(dir: &Path) -> Option<Self> {
        let bytes = std::fs::read(dir.join(FILE)).ok()?;
        serde_json::from_slice(&bytes)
            .inspect_err(|why| tracing::warn!(%why, "what came along can't be read"))
            .ok()
    }

    /// A person was told of it by whoever asked the server on `socket`.
    pub fn say(self, socket: &Path) {
        if let Ok(dir) = dir_of(socket) {
            let is_said = true;
            Self { is_said, ..self }.write(&dir);
        }
    }

    fn write(&self, dir: &Path) {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        if let Err(why) = write_atomic(&dir.join(FILE), &bytes) {
            tracing::warn!(%why, "what came along can't be written down");
        }
    }
}

/// Whether the server on `socket` ever ran, and so has sessions of its own.
#[must_use]
pub fn is_begun(socket: &Path) -> bool {
    dir_of(socket).is_ok_and(|dir| dir.join(STORE).exists())
}

/// The sessions that the server on `socket` has, by name, as its store says.
#[must_use]
pub fn session_names(socket: &Path) -> BTreeSet<String> {
    let names = dir_of(socket).map(|dir| names(&dir.join(STORE)).unwrap_or_default());
    names.unwrap_or_default()
}

/// The tabs of phux 1.x that never came to the server on `socket`: made after
/// it began, or not taken over then. Nothing when they can't be read.
#[must_use]
pub fn newer(socket: &Path) -> Vec<Newer> {
    let Some(dir) = dir_of(socket).ok().filter(|dir| is_usual(dir)) else {
        return Vec::new();
    };
    let known = Came::read(&dir).unwrap_or_default().panes;
    let old = read_old(SAID)
        .inspect_err(|why| tracing::debug!(%why, "what is newer in phux 1.x"))
        .ok()
        .flatten();
    old.map_or_default(|old| old.newer(&known))
}

/// Make the store at `path` with what the 1.x server has. `None` when that has
/// nothing, or nothing of it can come, which is written down.
pub(super) fn bring(path: &Path, now: Stamp) -> Option<Store> {
    let dir = path.parent()?;
    let made = read_old(WITHIN).and_then(|old| {
        let Some(old) = old else {
            return Ok(None);
        };
        // First: once there is a store, nobody else would say what may still
        // run in the old server.
        old.came().write(dir);
        let made = Store::create(path, &old.seed, now);
        made.map(Some).map_err(|why| why.to_string())
    });
    made.unwrap_or_else(|why| {
        tracing::warn!(%why, "nothing comes along from the 1.x server");
        let why = Some(why);
        Came {
            why,
            ..Came::default()
        }
        .write(dir);
        None
    })
}

/// Put what the 1.x server has in the place of the store of the server in
/// `dir`, which must not run. The old files stay, under other names.
///
/// # Errors
///
/// [`enum@Error`]: there is nothing to bring, or it can't be read, and nothing
/// was changed; or as [`super::restore`].
pub fn restore_old(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    if !is_usual(dir) {
        let why = "only the server on the usual socket takes over what phux 1.x had";
        return Err(Error::Place(why.to_owned()));
    }
    let old = read_old(ASKED).map_err(Error::Place)?;
    let old = old.ok_or_else(|| Error::Place("phux 1.x has no sessions here".to_owned()))?;
    // As a store of its own, so that it goes on past every number that the one
    // it replaces gave out.
    let made = tempfile::tempdir()?;
    let copy = made.path().join(STORE);
    drop(Store::create(&copy, &old.seed, now_stamp())?);
    // The words first, as in [`bring`].
    let before = Came::read(dir);
    old.came().write(dir);
    let done = restore(dir, &copy, true).inspect_err(|_| put_back(before, dir))?;
    Ok(done.kept)
}

fn put_back(before: Option<Came>, dir: &Path) {
    match before {
        Some(before) => before.write(dir),
        None => drop(std::fs::remove_file(dir.join(FILE))),
    }
}

impl Arrived {
    fn came(&self) -> Came {
        Came {
            along: self.along,
            panes: self.panes.clone(),
            ..Came::default()
        }
    }
}

/// `None` when there is nothing to bring.
fn read_old(within: Duration) -> Result<Option<Arrived>, String> {
    let socket = instance::runtime_dir().join(LINE_ONE_SOCKET);
    let store = store_in(&instance::state_dir(), &socket);
    let (done, comes) = mpsc::channel();
    // Whatever is wrong with that store, this server starts.
    let reads = move || {
        let theirs = loader::load().unwrap_or_default();
        let standing = standing(&theirs.mirrors, &theirs.producers);
        drop(done.send(arrive(&store, &standing)));
    };
    let reader = std::thread::Builder::new().name("phux-1x".to_owned());
    reader.spawn(reads).map_err(|why| why.to_string())?;
    match comes.recv_timeout(within) {
        Ok(Ok(old)) => Ok(Some(old).filter(|old| old.along != Along::default())),
        Ok(Err(Failure::NoStore(_) | Failure::Convert(migrate::Error::Empty))) => Ok(None),
        Ok(Err(why)) => Err(why.to_string()),
        Err(mpsc::RecvTimeoutError::Timeout) => Err("reading the 1.x store took too long".into()),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("the 1.x store can't be read".into()),
    }
}

impl Server {
    /// What came along and was not started here yet.
    fn waiting(&self) -> impl Iterator<Item = (BlockKey, &Pane)> {
        let panes = self.came.iter().flat_map(|came| &came.panes);
        let panes = panes.map(|(block, pane)| (*block, pane));
        panes.filter(|(block, _)| {
            let row = self.known.block(*block);
            row.is_some_and(|row| row.run.is_none())
        })
    }

    /// The blocks that are to begin by themselves, if they are only shells.
    fn came_along(&self) -> Vec<Ended> {
        self.waiting().map(|(block, _)| (block, None)).collect()
    }

    /// Leave all that came along to a person, but for a mere shell.
    pub(super) fn leave_to_person(&self, block: BlockKey, review: &mut Review) {
        let pane = self.waiting().find(|(key, _)| *key == block);
        let Some((_, pane)) = pane else {
            return;
        };
        if pane.is_shell && !review.needs_owner {
            return;
        }
        review.needs_owner = true;
        if pane.proc.as_ref().is_some_and(is_there) {
            review.summary.note = Some(STILL_THERE.to_owned());
        }
    }

    fn still_there(&self) -> Vec<BlockKey> {
        let runs = |pane: &Pane| pane.proc.as_ref().is_some_and(is_there);
        let there = self.waiting().filter(|(_, pane)| runs(pane));
        there.map(|(block, _)| block).collect()
    }
}

/// See [`again::stopped`]: what came along begins like what ended.
/// Without `is_wanted` nothing is to begin by itself.
pub(super) async fn begin(host: Host, over: Over, left: Left, is_wanted: bool) {
    let mut ended = Vec::new();
    if is_wanted {
        ended = again::with_a_server(&host);
        ended.extend(host.with(|server, _| server.came_along()));
    }
    // A creator may come much later than the others.
    let come_back = async {
        if is_wanted {
            makers::come_back(&host, COMES_WITHIN).await;
        }
    };
    join4(
        come_back,
        again::stopped(&host, over, &ended),
        follow(&host),
        left.late(&host, is_wanted),
    )
    .await;
}

/// Say it once a program in the old server has ended.
async fn follow(host: &Host) {
    let mut there = host.with(|server, _| server.still_there());
    while !there.is_empty() {
        tokio::time::sleep(LOOK).await;
        let now = host.with(|server, _| server.still_there());
        let mut over = again::over(host);
        for blocks in over.values_mut() {
            blocks.retain(|(block, _)| there.contains(block) && !now.contains(block));
        }
        again::stopped(host, over, &[]).await;
        there = now;
    }
}
