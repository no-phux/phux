//! The ways to other computers that this process or the one before it opened.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use phux_client::attach::NoServer;
use phux_config::socket::{default_socket_path, is_line_two};

/// The socket of a way that an attach opened, for the commands that its client
/// runs: they are processes of their own.
pub(crate) const WAY_ENV: &str = "PHUX_WAY";

/// A way that is open: its socket, the computer, and what goes over it.
pub(super) struct Way {
    pub(super) socket: PathBuf,
    pub(super) computer: String,
    pub(super) takes: Takes,
    /// How it is reached: `ssh`, `quic` and the like.
    #[cfg_attr(
        not(feature = "blood-tui"),
        expect(dead_code, reason = "only the Blood UI shows it")
    )]
    pub(super) through: &'static str,
    /// A server was started there for it.
    #[cfg_attr(
        not(feature = "line2"),
        expect(dead_code, reason = "only a 2.0 server's answers say it")
    )]
    pub(super) started: bool,
}

static WAYS: Mutex<Vec<Way>> = Mutex::new(Vec::new());

impl Way {
    pub(super) fn keep(self) {
        WAYS.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(self);
    }
}

/// What is done when no server runs there. On 1.x every command starts one,
/// also to come back. That goes when 1.x does, and this function with it.
pub(super) fn starts(asked: NoServer) -> NoServer {
    if is_line_two(&default_socket_path()) {
        asked
    } else {
        NoServer::Start
    }
}

/// What a way is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Takes {
    /// The command, with its targets.
    Targets,
    /// None of its targets: the file that `phux cp` reads, or a look at each
    /// computer. What the command says of a pane is of another one.
    Nothing,
}

/// The computer that this process's target is on, when it is another one:
/// for a miss to say where it looked.
pub(crate) fn asked() -> Option<String> {
    computer_of(|way| way.takes == Takes::Targets)
}

/// The computer behind `socket`.
pub(crate) fn asked_at(socket: &Path) -> Option<String> {
    computer_of(|way| way.socket == socket)
}

/// The computer behind `socket`, and how it is reached.
#[cfg(feature = "blood-tui")]
pub(in crate::commands::attach) fn behind(socket: &Path) -> Option<(String, &'static str)> {
    WAYS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|way| way.socket == socket)
        .map(|way| (way.computer.clone(), way.through))
}

/// Whether phux was started on the computer of this process's target.
#[cfg(feature = "line2")]
pub(crate) fn has_started() -> bool {
    computer_of(|way| way.started).is_some()
}

/// Whether what `socket` leads to is on another computer.
pub(crate) fn is_way(socket: &Path) -> bool {
    asked_at(socket).is_some() || std::env::var_os(WAY_ENV).is_some_and(|way| way == socket)
}

pub(super) fn computer_of(is: impl Fn(&Way) -> bool) -> Option<String> {
    WAYS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|way| is(way))
        .map(|way| way.computer.clone())
}
