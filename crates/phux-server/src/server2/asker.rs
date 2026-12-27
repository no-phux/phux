//! Who is at the other end of the socket, and what its words mean.
//!
//! The kernel says which process connected. A process that runs in the
//! session of a block's program, or was started by one that does, asks from
//! that block: `self` is it, and what it opens was opened by it. That is all
//! it changes. Whoever connects is the owner either way, and nothing a client
//! says about itself counts.
//!
//! A program that leaves its block, as a daemon does, asks from none, as a
//! person at a terminal does. Its environment still says where it was started,
//! so it is not taken for a person where only one may say yes. That finds
//! accidents: whoever means to can drop the variables.
//!
//! A sandbox hides nothing here: the kernel gives the number that the process
//! has for this server, also when it has another inside.

use std::path::Path;

use nix::unistd::{Pid, getsid};
use phux_core::ProcIdentity;
use phux_core::block::{BlockRef, Caller, Evidence};
use phux_protocol::v2::client::Resolve;
use phux_protocol::v2::server::Resolved;
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::pane_env::{TERMINAL_ID_ENV, TERMINAL_SERVER_ENV};
use phux_resource::proc_query::{ancestry, proc_identity, process_env, process_parent};

use super::client::Client;
use super::host::{Server, owner};
use crate::edge2::{Asker, Meant, No, resolve};

/// How far up from the process that connected this looks.
const GENERATIONS: usize = 64;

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

impl Server {
    /// The owner, and the block they ask from when the process is in one.
    /// Whether it is in none has to be seen too: it is
    /// [`Evidence::Unconfirmed`] when not all processes above it can be read,
    /// or it has no number for this server (0).
    pub(super) fn caller(&self, pid: i32) -> Caller {
        let block = sessions(pid).find_map(|leader| self.led_by(leader));
        let evidence = match block {
            Some(_) => Evidence::SameSession,
            None if ancestry(pid).complete => Evidence::Issued,
            None => Evidence::Unconfirmed,
        };
        Caller {
            block,
            evidence,
            ..owner()
        }
    }

    /// Whether this process was started in a block of this server, and is in
    /// none now. What the server runs itself, such as a hook, has the same
    /// variables and never was in one. Nor was what the system started for a
    /// pane, such as an app with `open` on a Mac: it runs in the session of
    /// init, which nothing gets into from a pane.
    pub(super) fn has_left_a_block(&self, pid: i32) -> bool {
        let above = ancestry(pid).pids;
        let is_ours = above.contains(&std::process::id().cast_signed());
        let is_of_init = sessions(pid).any(|leader| leader == 1);
        !is_ours && !is_of_init && above.into_iter().any(|pid| is_marked(pid, &self.at))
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
