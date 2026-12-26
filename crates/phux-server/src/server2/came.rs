//! What came along from the 1.x server when this one began.
//!
//! The first start of the server on the usual socket reads the 1.x store,
//! which stays as it is, and begins with its sessions. That happens once: from
//! then on there is a 2.0 store, also when everything in it was closed.
//!
//! Its programs stay in the old server. A shell is only where a person types,
//! so each begins anew in its folder. Anything else waits for a person: it may
//! still run there, and an agent's conversation would then be open twice.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use phux_config::socket::LINE_ONE_SOCKET;
use phux_config::{instance, loader};
use phux_core::Stamp;
use phux_core::block::BlockKey;
use phux_resource::creator::Review;
use phux_resource::proc_query::is_there;
use serde::{Deserialize, Serialize};

use super::again::{self, Ended, Over};
use super::host::{Host, Server};
use super::place::dir_of;
use crate::autosave::write_atomic;
use crate::migrate::preview::{Failure, standing};
use crate::migrate::{Along, Arrived, Error, Pane, arrive};
use crate::org_store::store_in;
use crate::org_store::v2::Store;

const FILE: &str = "came-along.json";

/// How long it may take. Whoever started this server waits six seconds for it.
const WITHIN: Duration = Duration::from_secs(4);

/// How often it is looked whether a program in the old server has ended.
const LOOK: Duration = Duration::from_secs(5);

const STILL_THERE: &str =
    "It still runs in the old phux server, so starting it here runs it twice.";

/// See the [module](self). It is kept beside the store.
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

    /// Not before the store is there: without one, a directory with a file in it
    /// is somebody else's.
    pub(super) fn write(&self, dir: &Path) {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        if let Err(why) = write_atomic(&dir.join(FILE), &bytes) {
            tracing::warn!(%why, "what came along can't be written down");
        }
    }
}

/// Make the store at `path` with what the 1.x server has. `None` when that has
/// nothing. With a reason in it, there is no store yet.
pub(super) fn bring(path: &Path, now: Stamp) -> Option<Came> {
    Some(match read_old() {
        Ok(None) => return None,
        Ok(Some(old)) => match Store::create(path, &old.seed, now) {
            Ok(_) => Came {
                along: old.along,
                panes: old.panes,
                ..Came::default()
            },
            Err(why) => nothing(why.to_string()),
        },
        Err(why) => nothing(why),
    })
}

fn nothing(why: String) -> Came {
    tracing::warn!(%why, "nothing comes along from the 1.x server");
    Came {
        why: Some(why),
        ..Came::default()
    }
}

/// `None` when there is nothing to bring.
fn read_old() -> Result<Option<Arrived>, String> {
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
    match comes.recv_timeout(WITHIN) {
        Ok(Ok(old)) => Ok(Some(old).filter(|old| old.along != Along::default())),
        Ok(Err(Failure::NoStore(_) | Failure::Convert(Error::Empty))) => Ok(None),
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

/// See [`again::stopped`]: what came along begins like what `ended`. `None` when
/// nothing is to begin by itself.
pub(super) async fn begin(host: Host, over: Over, ended: Option<Vec<Ended>>) {
    let ended = ended.map_or_else(Vec::new, |ended| {
        let came = host.with(|server, _| server.came_along());
        [ended, came].concat()
    });
    again::stopped(&host, over, &ended).await;
    follow(&host).await;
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
