//! What the server process before left for this one.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::os::fd::{FromRawFd as _, OwnedFd, RawFd};
use std::sync::Arc;
use std::time::Duration;

use phux_core::block::CreatorName;
use phux_resource::creator::{Carried, Hold, Resume};
use tokio::net::UnixListener;

use super::children;
use super::file::read;
use super::memory::Memory;
use super::{Again, Key};
use crate::server::host::{Host, Server};
use crate::server::terminal::child_of;

/// How long the creators have to take their runs back.
const BACK_WITHIN: Duration = Duration::from_secs(5);

/// See the [module](self).
pub(in crate::server) struct Before {
    listener: UnixListener,
    /// Each run in `runs` holds it too, however late its creator takes it.
    file: Arc<File>,
    runs: BTreeMap<CreatorName, BTreeMap<Key, Resume>>,
    memory: Memory,
    /// The processes that a creator goes on with, or that are one.
    known: BTreeSet<i32>,
}

impl Before {
    /// What the server process before left, if there was one. When that can't be
    /// read its programs are lost, and the records say so.
    pub(in crate::server) fn of(again: Option<&Again>) -> Option<Self> {
        let again = again?;
        let before = Self::take(again.resume?)
            .inspect_err(|why| tracing::error!(%why, "nothing goes on from the server before"))
            .ok();
        let known = before
            .as_ref()
            .map_or_default(|before| before.known.clone());
        tokio::task::spawn_local(children::wait_for(again.children.clone(), known));
        before
    }

    /// Take over what the open file `fd` names.
    fn take(fd: RawFd) -> io::Result<Self> {
        let file = Arc::new(File::from(inherited(fd)?));
        let (head, states, memory) = read(&file).map_err(io::Error::other)?;
        let listener = std::os::unix::net::UnixListener::from(inherited(head.listener)?);
        listener.set_nonblocking(true)?;
        let known = states.iter().filter_map(child_of);
        let known = known.chain(memory.maker_pids()).collect();
        let mut runs: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
        for (line, state) in head.runs.into_iter().zip(states) {
            let fds = line.fds.into_iter().map(inherited);
            let holds = file.clone();
            let carried = Carried {
                state,
                fds: fds.collect::<io::Result<_>>()?,
                hold: Hold::new(move || drop(holds)),
            };
            let start = line.start;
            let key = (start.block.block, start.run);
            let of = runs.entry(line.creator).or_default();
            of.insert(key, Resume { start, carried });
        }
        Ok(Self {
            listener: UnixListener::from_std(listener)?,
            file,
            runs,
            memory,
            known,
        })
    }

    /// Where the terminals are.
    pub(in crate::server) const fn file(&self) -> &Arc<File> {
        &self.file
    }

    /// The runs that go on, when only `creators` are there to take them.
    pub(in crate::server) fn keys(&mut self, creators: &BTreeSet<CreatorName>) -> BTreeSet<Key> {
        self.runs.retain(|creator, _| creators.contains(creator));
        let runs = self.runs.values();
        runs.flat_map(BTreeMap::keys).copied().collect()
    }

    /// Those of one creator.
    pub(in crate::server) fn runs_of(&mut self, creator: &CreatorName) -> BTreeMap<Key, Resume> {
        self.runs.remove(creator).unwrap_or_default()
    }

    /// Wait until every run is with its creator again, or lost, and know again
    /// what the server before knew. Then others may connect.
    pub(in crate::server) async fn went_on(
        self,
        host: &Host,
        keys: &BTreeSet<Key>,
    ) -> UnixListener {
        // What is not on disk yet when the machine fails says of runs that they
        // are here, and those are gone then.
        host.wait_for_disk(false);
        let is_back = |server: &Server| {
            let mut left = server.known.after_restart(server.id);
            !left.any(|(block, run, _)| keys.contains(&(block, run)))
        };
        if !host.until(BACK_WITHIN, is_back).await {
            tracing::error!("some runs did not come back after the upgrade");
        }
        host.wait_for_disk(true);
        host.with(|server, now| server.remember(self.memory, now));
        self.listener
    }
}

/// A descriptor that was left open for this process, and for nothing that it
/// starts.
pub(super) fn inherited(fd: RawFd) -> io::Result<OwnedFd> {
    if fd <= libc::STDERR_FILENO {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    // SAFETY: the process before opened it for this one alone and named it
    // here once. When it is not open, the next call says so.
    #[expect(unsafe_code, reason = "a number is all that crosses an exec")]
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
    Ok(fd)
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::io::Write as _;
    use std::os::fd::IntoRawFd as _;
    use std::sync::Arc;

    use phux_core::block::{BlockKey, HostKey};

    use super::Before;

    #[tokio::test]
    async fn a_run_that_is_late_still_finds_the_file() -> Result<(), Box<dyn Error>> {
        let home = tempfile::tempdir()?;
        let listener = std::os::unix::net::UnixListener::bind(home.path().join("s"))?.into_raw_fd();
        let head = serde_json::json!({
            "listener": listener,
            "runs": [{
                "creator": "acme.app", "format": "b/1", "bytes": 0, "fds": [],
                "start": {
                    "block": {
                        "host": HostKey::from_bytes([1; 16]), "block": BlockKey::from_bytes([2; 16]),
                    },
                    "run": 1, "flavor": "shell", "options": {"format": "a/1", "bytes": ""},
                },
            }],
        });
        let mut file = tempfile::tempfile()?;
        file.write_all(crate::upgrade::TWO)?;
        writeln!(file, "{head}")?;
        let mut before = Before::take(file.into_raw_fd())?;
        let file = Arc::downgrade(before.file());
        let late = before.runs_of(&"acme.app".parse()?);
        drop(before);
        assert!(late.len() == 1 && file.upgrade().is_some());
        drop(late);
        assert!(file.upgrade().is_none());
        Ok(())
    }
}
