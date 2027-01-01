//! The ways to other computers that this process or the one before it opened.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::commands::link_error::set_asked;

/// The socket of a way that an attach opened, for the commands that its client
/// runs: they are processes of their own.
pub(crate) const WAY_ENV: &str = "PHUX_WAY";

/// A way that is open: its socket, the computer, and what goes over it.
pub(super) struct Way {
    pub(super) socket: PathBuf,
    pub(super) computer: String,
    pub(super) takes: Takes,
    /// How it is reached: `ssh`, `quic` and the like.
    pub(super) through: &'static str,
    /// A server was started there for it.
    pub(super) started: bool,
}

static WAYS: Mutex<Vec<Way>> = Mutex::new(Vec::new());

impl Way {
    pub(super) fn keep(self) {
        if self.takes == Takes::Targets {
            set_asked(&self.computer);
        }
        WAYS.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(self);
    }
}

#[cfg(test)]
pub(crate) fn way_of_test(socket: &Path, computer: &str) {
    Way {
        socket: socket.to_owned(),
        computer: computer.to_owned(),
        takes: Takes::Nothing,
        through: "quic",
        started: false,
    }
    .keep();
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
pub(in crate::commands::attach) fn behind(socket: &Path) -> Option<(String, &'static str)> {
    WAYS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|way| way.socket == socket)
        .map(|way| (way.computer.clone(), way.through))
}

/// Whether phux was started on the computer of this process's target.
pub(crate) fn has_started() -> bool {
    computer_of(|way| way.started).is_some()
}

/// Whether what `socket` leads to is on another computer.
pub(crate) fn is_way(socket: &Path) -> bool {
    asked_at(socket).is_some() || std::env::var_os(WAY_ENV).is_some_and(|way| way == socket)
}

/// Whether the server at `socket` is on this computer: phux answers there. A
/// socket that ssh forwards leads to another one.
pub(crate) async fn is_near(socket: &Path) -> std::io::Result<bool> {
    let peer = tokio::net::UnixStream::connect(socket).await?.peer_cred();
    let program = (peer.ok())
        .and_then(|peer| peer.pid())
        .and_then(phux_resource::proc_query::process_executable);
    let name = program.as_deref().and_then(Path::file_name);
    Ok(name.is_some_and(|name| name.to_string_lossy().starts_with("phux")))
}

pub(super) fn computer_of(is: impl Fn(&Way) -> bool) -> Option<String> {
    WAYS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|way| is(way))
        .map(|way| way.computer.clone())
}
