//! A second socket, for programs that speak a protocol that is not phux's.
//!
//! An [`Interpreter`] speaks with a program that comes there, and has a
//! connection to this server for that one alone. The server lets it in as that
//! program: who it is was read here, from the kernel, where the program came
//! in. So what is asked through an interpreter counts as asked by whoever
//! asked it, and an interpreter can't be anybody else, nor itself.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use phux_core::block::Evidence;
use phux_terminal_api::launch::set_pane_env;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Semaphore;

use super::listeners::pid_of;
use super::peer::own_peer;
use super::socket::{Entry, TRIES_AGAIN, serve};
use crate::auth::ConnectionIdentity;
use crate::ssh_agent::bind;

/// How long it may speak with one program.
const WITHIN: Duration = Duration::from_secs(7);

/// How many programs it speaks with at once. One more is hung up on.
const AT_ONCE: usize = 32;

/// Speaks with the program on the first stream until that is served.
///
/// The second is a connection to this server that counts as that program's.
/// There is none when the server can't tell which program it is, which should
/// be said.
pub type Speaks =
    fn(UnixStream, Option<UnixStream>) -> Pin<Box<dyn Future<Output = std::io::Result<()>>>>;

/// What speaks another protocol for this server.
#[derive(Debug, Clone, Copy)]
pub struct Interpreter {
    /// What its socket's name has after that of the server's.
    pub name: &'static str,
    /// The variable in which the programs of terminals find that socket.
    pub variable: &'static str,
    /// What it does.
    pub speaks: Speaks,
}

impl Interpreter {
    /// Take its socket, and tell the programs that start from now on.
    pub(super) fn listen(self, server: &Path) -> Option<Listening> {
        let mut name = server.file_name()?.to_os_string();
        name.push(".");
        name.push(self.name);
        let path = server.with_file_name(name);
        let listener = bind(&path)
            .inspect_err(|why| tracing::warn!(path = %path.display(), %why, "nobody speaks there"))
            .ok()?;
        set_pane_env(vec![(OsString::from(self.variable), path.clone().into())]);
        Some(Listening {
            speaks: self.speaks,
            path,
            listener,
        })
    }
}

/// An interpreter that can be reached.
#[derive(Debug)]
pub(super) struct Listening {
    speaks: Speaks,
    path: PathBuf,
    listener: UnixListener,
}

impl Drop for Listening {
    fn drop(&mut self) {
        drop(std::fs::remove_file(&self.path));
    }
}

impl Listening {
    /// Take in programs until the task is stopped.
    pub(super) async fn accept(self, entry: Entry) {
        let room = Arc::new(Semaphore::new(AT_ONCE));
        loop {
            let program = match entry.taken(async || self.listener.accept().await).await {
                Ok((program, _)) => program,
                Err(error) => {
                    tracing::warn!(%error, "a program was not taken in");
                    tokio::time::sleep(TRIES_AGAIN).await;
                    continue;
                }
            };
            let (Some(identity), Ok(place)) =
                (own_peer(&program), Arc::clone(&room).try_acquire_owned())
            else {
                continue;
            };
            let (entry, speaks) = (entry.clone(), self.speaks);
            tokio::task::spawn_local(async move {
                let speaks = async {
                    let connection = connected(&entry, identity).await;
                    speaks(program, connection).await
                };
                if let Ok(Err(why)) = tokio::time::timeout(WITHIN, speaks).await {
                    tracing::debug!(%why, "a program left before it was answered");
                }
                drop(place);
            });
        }
    }
}

/// A connection to this server that is the one of `identity`, unless nobody can
/// say what block that one is in or that it is in none.
async fn connected(entry: &Entry, identity: ConnectionIdentity) -> Option<UnixStream> {
    let pid = pid_of(&identity)?;
    let caller = entry.host.caller(pid).await;
    if caller.evidence == Evidence::Unconfirmed {
        return None;
    }
    let (theirs, here) = UnixStream::pair()
        .inspect_err(|error| tracing::warn!(%error, "a program was not let in"))
        .ok()?;
    tokio::task::spawn_local(serve(entry.clone(), identity, here));
    Some(theirs)
}
