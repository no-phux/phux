//! Who is at the other end of the socket, and what its words mean.
//!
//! The kernel says which process connected. A process that runs in the
//! session of a block's program, or was started by one that does, asks from
//! that block: `self` is it, and what it opens was opened by it. That is all
//! it changes. Whoever connects is the owner either way, and nothing a client
//! says about itself counts.
//!
//! A program that leaves its block, as a daemon does, asks from none, as a
//! person at a terminal does. So does what the creator of another kind of block
//! starts. Their environment still says where they were started, so they are
//! not taken for a person where only one may say yes. That finds accidents:
//! whoever means to can drop the variables.
//!
//! A program may ask before its start is on record. It waits for that, and is
//! taken for nobody when it waits too long. So is one that goes on when its
//! block is gone.
//!
//! A sandbox hides nothing here: the kernel gives the number that the process
//! has for this server, also when it has another inside.

mod placed;

use std::path::Path;
use std::time::Duration;

use nix::unistd::{Pid, getsid};
use phux_config::socket::{CREATOR_SERVER_ENV, TERMINAL_ID_ENV, TERMINAL_SERVER_ENV, same_socket};
use phux_core::ProcIdentity;
use phux_core::block::{BlockKey, BlockRef, Caller, Evidence, RunId, RunState};
use phux_protocol::v2::client::Resolve;
use phux_protocol::v2::server::Resolved;
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::proc_query::{ancestry, proc_identity, process_env, process_parent};

use super::client::Client;
use super::host::{Host, Server, owner};
use crate::edge::{Asker, Meant, No, resolve};

/// How far up from the process that connected this looks.
const GENERATIONS: usize = 64;

/// How long a program waits for its start to be on record. A store that failed
/// is tried again after a second.
const ON_RECORD_WITHIN: Duration = Duration::from_secs(3);

/// The process sessions that this process and those above it run in, the
/// nearest first.
fn sessions(pid: i32) -> impl Iterator<Item = i32> {
    std::iter::successors(Some(pid).filter(|pid| *pid > 0), |pid| {
        process_parent(*pid).filter(|up| *up > 1)
    })
    .take(GENERATIONS)
    .filter_map(|pid| getsid(Some(Pid::from_raw(pid))).ok())
    .map(Pid::as_raw)
}

/// Whether a process was started with the variables that a block's program has
/// from the server at `socket`. False when that can't be read. `PHUX_SOCKET`
/// does not tell: whoever goes to this server from a pane of another sets it.
fn is_marked(pid: i32, socket: &Path) -> bool {
    let found = process_env(pid, &[TERMINAL_ID_ENV, TERMINAL_SERVER_ENV]);
    matches!(found.as_deref(), Some([_, (_, at)]) if Path::new(at) == socket)
}

/// Whether a process is a creator of the server at `socket`, or was started by
/// one.
fn is_of_a_creator(pid: i32, socket: &Path) -> bool {
    let found = process_env(pid, &[CREATOR_SERVER_ENV]);
    matches!(found.as_deref(), Some([(_, at)]) if same_socket(Path::new(at), socket))
}

/// Whether this server started that process, or what started it. It is not below
/// itself.
fn is_below_this_server(pid: i32) -> bool {
    let this = std::process::id().cast_signed();
    pid != this && ancestry(pid).pids.contains(&this)
}

/// Whether this server started that process, or what started it, for a block.
/// Such a program leads a session of its own. What the server runs itself, such
/// as a hook, stays in the session of the server. What a creator starts is told
/// by its environment.
fn is_of_a_run(pid: i32, socket: &Path) -> bool {
    let this = std::process::id().cast_signed();
    let first = std::iter::successors(Some(pid), |pid| process_parent(*pid).filter(|up| *up > 1))
        .take(GENERATIONS)
        .find(|pid| process_parent(*pid) == Some(this));
    let session = |pid: i32| getsid(Some(Pid::from_raw(pid))).ok();
    first.is_some_and(|first| {
        session(first).is_none_or(|of| Some(of) != session(this)) && !is_of_a_creator(first, socket)
    })
}

/// Whether a process that is in no block was started in one, or by a creator.
/// `sessions` are those that it and the processes above it run in.
///
/// What the server runs itself, such as a hook, has the variables of a block
/// and never was in one. Nor was what the system started for a pane, such as an
/// app with `open` on a Mac: it runs in the session of init, which nothing gets
/// into from a pane. A server that runs as a service can be in that one too.
fn has_left(
    sessions: &[i32],
    is_ours: bool,
    is_of_a_creator: impl FnOnce() -> bool,
    is_marked: impl FnOnce() -> bool,
) -> bool {
    if !is_ours && sessions.contains(&1) {
        return false;
    }
    is_of_a_creator() || !is_ours && is_marked()
}

impl Host {
    /// Who that process is ([`Server::caller`]). Only one that this server
    /// started waits, and only for the starts that are under way now.
    pub(super) async fn caller(&self, pid: i32) -> Caller {
        let starts = self.with(|server, _| server.may_be_starting(pid));
        let is_on_record = starts.is_empty()
            || self
                .until(ON_RECORD_WITHIN, |server| !server.has_any_of(&starts))
                .await;
        let mut caller = self.with(|server, _| server.caller(pid));
        if caller.block.is_none() && !is_on_record {
            caller.evidence = Evidence::Unconfirmed;
        }
        caller
    }
}

impl Server {
    /// The runs that start now, when this process may be the program of one.
    fn may_be_starting(&self, pid: i32) -> Vec<(BlockKey, RunId)> {
        let starts: Vec<_> = self.starting().collect();
        let may_be = !starts.is_empty()
            && is_below_this_server(pid)
            && !sessions(pid).any(|leader| self.led_by(leader).is_some());
        if may_be { starts } else { Vec::new() }
    }

    fn has_any_of(&self, starts: &[(BlockKey, RunId)]) -> bool {
        self.starting().any(|start| starts.contains(&start))
    }

    /// The runs whose creator is built in and has not said yet that they
    /// started. What another creator starts is told by its environment.
    fn starting(&self) -> impl Iterator<Item = (BlockKey, RunId)> {
        self.known.blocks().filter_map(|block| {
            let run = block.run.as_ref()?;
            let is_ours = self.registry.is_linked_name(&block.made_by.creator);
            (is_ours && run.state == RunState::Starting).then_some((block.key, run.id))
        })
    }

    /// The owner, and the block they ask from when the process is in one.
    /// Whether it is in none has to be seen too: it is
    /// [`Evidence::Unconfirmed`] when not all processes above it can be read,
    /// it has no number for this server (0), it was started for a block that is
    /// gone, or nothing says where it was started. Ask [`Host::caller`] first:
    /// this does not wait for a start.
    pub(super) fn caller(&self, pid: i32) -> Caller {
        let block = sessions(pid).find_map(|leader| self.led_by(leader));
        let evidence = match block {
            Some(_) => Evidence::SameSession,
            None if self.is_outside(pid) => Evidence::Issued,
            None => Evidence::Unconfirmed,
        };
        Caller {
            block,
            evidence,
            ..owner()
        }
    }

    /// Whether it is seen that this process, which is in no block, was started
    /// outside of this server's blocks.
    fn is_outside(&self, pid: i32) -> bool {
        ancestry(pid).complete && !is_of_a_run(pid, &self.at) && placed::is_placed(pid)
    }

    /// Whether this process was started in a block of this server or by a
    /// creator, and is in none now.
    pub(super) fn has_left_a_block(&self, pid: i32) -> bool {
        if is_of_a_run(pid, &self.at) {
            return true;
        }
        let sessions: Vec<_> = sessions(pid).collect();
        let above = ancestry(pid).pids;
        let is_ours = above.contains(&std::process::id().cast_signed());
        let is_of_a_creator = || above.iter().any(|pid| is_of_a_creator(*pid, &self.at));
        let is_marked = || above.iter().any(|pid| is_marked(*pid, &self.at));
        has_left(&sessions, is_ours, is_of_a_creator, is_marked)
    }

    /// Who a client is.
    pub(super) fn caller_of(&self, client: u32) -> Caller {
        let one = self.clients.get(&client);
        one.map_or_else(owner, |one| one.caller.clone())
    }

    /// The block whose program leads this process session.
    fn led_by(&self, leader: i32) -> Option<BlockRef> {
        let is_it = |proc: &ProcIdentity| {
            proc.pid == leader && proc_identity(leader).as_ref() == Some(proc)
        };
        let block = self.known.blocks().find(|block| {
            let run = block.run.as_ref().filter(|run| run.state.may_be_running());
            let proc = run.and_then(|run| run.proc.as_ref());
            proc.is_some_and(|proc| is_it(proc))
        })?;
        Some(BlockRef {
            host: self.known.host(),
            block: block.key,
        })
    }

    /// Answer `RESOLVE`.
    pub(super) fn resolve(&self, client: &Client, ask: &Resolve) -> Result<(), No> {
        let of = ask.of.map(|of| BlockRef {
            host: phux_core::block::HostKey::from_bytes(*of.host.as_bytes()),
            block: phux_core::block::BlockKey::from_bytes(*of.block.as_bytes()),
        });
        let asker = Asker {
            block: client.caller.block,
            viewer: &client.viewer(),
            here: &self.name,
        };
        match resolve(&ask.words, of, &asker, &self.known)? {
            Meant::Blocks(matches) => {
                client.out.say(Resolved {
                    request_id: ask.request_id,
                    matches: Box::new(matches),
                    more: None,
                });
                Ok(())
            }
            Meant::Elsewhere { host, .. } => {
                let why = format!("no computer '{host}' is reached from here");
                Err(No::new(ErrorCode::NotFound, "not_found", why))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::has_left;

    /// What [`has_left`] says of a process in these sessions, which may be
    /// below this server, when a creator or a block started it.
    fn said(sessions: &[i32], is_ours: bool) -> (bool, bool) {
        let by = |creator: bool| has_left(sessions, is_ours, || creator, || !creator);
        (by(true), by(false))
    }

    #[test]
    fn a_service_knows_what_its_creators_started() {
        assert_eq!(said(&[70, 60], true), (true, false));
        // launchd runs a service in its own session.
        assert_eq!(said(&[70, 1], true), (true, false));
    }

    #[test]
    fn what_the_system_started_for_a_pane_is_the_persons() {
        assert_eq!(said(&[70], false), (true, true));
        assert_eq!(said(&[70, 1], false), (false, false));
        assert!(!has_left(&[70], false, || false, || false));
    }
}
