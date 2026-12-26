//! The ways to other computers that this process or the one before it opened.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// The socket of a way that an attach opened, for the commands that its client
/// runs: they are processes of their own.
pub(crate) const WAY_ENV: &str = "PHUX_WAY";

/// A way that is open: its socket, the computer, and what goes over it.
struct Way {
    socket: PathBuf,
    computer: String,
    takes: Takes,
}

static WAYS: Mutex<Vec<Way>> = Mutex::new(Vec::new());

/// What a way is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Takes {
    /// The command, with its targets.
    Targets,
    /// Only the file that `phux cp` reads. What it says of a pane is of another
    /// computer.
    File,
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

/// Whether what `socket` leads to is on another computer.
pub(crate) fn is_way(socket: &Path) -> bool {
    asked_at(socket).is_some() || std::env::var_os(WAY_ENV).is_some_and(|way| way == socket)
}

pub(super) fn opened(socket: &Path, computer: &str, takes: Takes) {
    let mut ways = WAYS.lock().unwrap_or_else(PoisonError::into_inner);
    ways.push(Way {
        socket: socket.to_owned(),
        computer: computer.to_owned(),
        takes,
    });
}

/// Whether this process opened a way at all.
pub(super) fn any_open() -> bool {
    computer_of(|_| true).is_some()
}

fn computer_of(is: impl Fn(&Way) -> bool) -> Option<String> {
    WAYS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|way| is(way))
        .map(|way| way.computer.clone())
}
