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

use super::Key;
use super::file::read;
use super::memory::Memory;
use crate::org_store::v2::Error;
use crate::server2::host::{Host, Server};

/// How long the creators have to take their runs back.
const BACK_WITHIN: Duration = Duration::from_secs(5);

/// See the [module](self).
pub(in crate::server2) struct Before {
    listener: UnixListener,
    file: Arc<File>,
    runs: BTreeMap<CreatorName, BTreeMap<Key, Resume>>,
    memory: Memory,
}

impl Before {
    /// Take over what the open file `fd` names.
    pub(in crate::server2) fn take(fd: RawFd) -> io::Result<Self> {
        let file = File::from(inherited(fd)?);
        let (head, states, memory) = read(&file).map_err(io::Error::other)?;
        let listener = std::os::unix::net::UnixListener::from(inherited(head.listener)?);
        listener.set_nonblocking(true)?;
        let mut runs: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
        for (line, state) in head.runs.into_iter().zip(states) {
            let fds = line.fds.into_iter().map(inherited);
            let carried = Carried {
                state,
                fds: fds.collect::<io::Result<_>>()?,
                hold: Hold::default(),
            };
            let start = line.start;
            let key = (start.block.block, start.run);
            let of = runs.entry(line.creator).or_default();
            of.insert(key, Resume { start, carried });
        }
        Ok(Self {
            listener: UnixListener::from_std(listener)?,
            file: Arc::new(file),
            runs,
            memory,
        })
    }

    /// Where the terminals are.
    pub(in crate::server2) fn file(&self) -> Arc<File> {
        self.file.clone()
    }

    /// The runs that go on, when only `creators` are there to take them.
    pub(in crate::server2) fn keys(&mut self, creators: &BTreeSet<CreatorName>) -> BTreeSet<Key> {
        self.runs.retain(|creator, _| creators.contains(creator));
        let runs = self.runs.values();
        runs.flat_map(BTreeMap::keys).copied().collect()
    }

    /// Those of one creator.
    pub(in crate::server2) fn runs_of(&mut self, creator: &CreatorName) -> BTreeMap<Key, Resume> {
        self.runs.remove(creator).unwrap_or_default()
    }

    /// Wait until every run is with its creator again, or lost, and know again
    /// what the server before knew. Then others may connect.
    pub(in crate::server2) async fn went_on(
        self,
        host: &Host,
        keys: &BTreeSet<Key>,
    ) -> Result<UnixListener, Error> {
        // What is not on disk yet when the machine fails says of runs that they
        // are here, and those are gone then.
        host.wait_for_disk(false)?;
        let is_back = |server: &Server| {
            let mut left = server.known.after_restart(server.id);
            !left.any(|(block, run, _)| keys.contains(&(block, run)))
        };
        if !host.until(BACK_WITHIN, is_back).await {
            tracing::error!("some runs did not come back after the upgrade");
        }
        host.wait_for_disk(true)?;
        host.with(|server, now| server.remember(self.memory, now));
        Ok(self.listener)
    }
}

/// A descriptor that was left open for this process, and for nothing that it
/// starts.
fn inherited(fd: RawFd) -> io::Result<OwnedFd> {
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
