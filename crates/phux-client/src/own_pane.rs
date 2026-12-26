//! Whether this process runs in the pane its environment names.
//!
//! phux gives every pane `PHUX_TERMINAL_ID`, and every process the pane
//! starts inherits it, including one that later leaves: a daemon, a service
//! an agent started, a program in another multiplexer. So the variable is
//! only a claim. [`resolve`] checks it against the processes: the pane's own
//! process, as its server reports it, must be an ancestor of this one or
//! lead its session.
//!
//! A claim that could not be checked is not one that was disproved: an agent
//! whose server is slow is still in its pane, so [`Caller`] never makes it
//! somebody else. [`Certainty`] tells the cases apart.
//!
//! This keeps phux from acting for the wrong pane by mistake. It is not a
//! security boundary: every process that reaches the owner's socket already
//! has the owner's rights, and can name any pane outright.

use std::path::Path;

use crate::spawn::{TERMINAL_ID_ENV, parse_terminal_id, same_socket};

mod caller;
mod check;
mod tmux;

pub use caller::{Caller, Refused};

/// The pane this process runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnPane {
    /// The environment names no pane on this server.
    None,
    /// This process runs in this pane.
    Confirmed(u32),
    /// The environment names a pane this process is not shown to run in.
    Doubted(Doubt),
}

/// A pane this process was told it runs in, and why phux does not agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doubt {
    /// The pane as `PHUX_TERMINAL_ID` names it, `@5`.
    pub claimed: String,
    /// [`Self::claimed`] as a pane id; `None` when it is not one.
    pub id: Option<u32>,
    /// What is known of it.
    pub certainty: Certainty,
    /// Why, as a clause.
    pub reason: String,
    /// This is a server hook and the pane is the one its event is about:
    /// what the hook acts on, never who it is.
    pub hook: bool,
}

/// How far a pane this process was told it runs in is in doubt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Certainty {
    /// This process does not run there.
    Disproved,
    /// It could not be told, and may be on another try.
    Unknown,
    /// It cannot be told from here: a sandbox or container hides the pane's
    /// processes, and the server does not say. Asking again never helps, and
    /// agents run their shells this way, so the pane is taken at its word.
    Hidden,
}

impl Doubt {
    /// Whether this process is shown not to run in the pane.
    #[must_use]
    pub const fn disproved(&self) -> bool {
        matches!(self.certainty, Certainty::Disproved)
    }
}

impl std::fmt::Display for Doubt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let unchecked = if self.disproved() {
            ""
        } else {
            "phux could not check that this process runs there: "
        };
        write!(
            f,
            "{TERMINAL_ID_ENV} names pane {}, but {unchecked}{}",
            self.claimed, self.reason
        )
    }
}

impl OwnPane {
    /// The pane a command that names none acts on: this one, one it could
    /// not check, or in a server hook the one its event is about.
    #[must_use]
    pub const fn target(&self) -> Option<u32> {
        match self {
            Self::Confirmed(id) => Some(*id),
            Self::Doubted(doubt) if doubt.hook || !doubt.disproved() => doubt.id,
            Self::None | Self::Doubted(_) => None,
        }
    }

    /// The pane, when confirmed.
    #[must_use]
    pub const fn id(&self) -> Option<u32> {
        match self {
            Self::Confirmed(id) => Some(*id),
            Self::None | Self::Doubted(_) => None,
        }
    }

    /// Why the pane the environment names is in doubt, when it is.
    #[must_use]
    pub const fn doubt(&self) -> Option<&Doubt> {
        match self {
            Self::Doubted(doubt) => Some(doubt),
            Self::None | Self::Confirmed(_) => None,
        }
    }
}

/// The pane of the server at `socket` this process runs in.
///
/// A pane of another server, by `PHUX_SOCKET`, is [`OwnPane::None`]: its id
/// means nothing here. Blocks for at most two seconds, and works inside or outside an async runtime.
#[must_use]
pub fn resolve(socket: &Path) -> OwnPane {
    let raw = std::env::var(TERMINAL_ID_ENV).ok();
    let env_socket = std::env::var_os("PHUX_SOCKET");
    let env_socket = env_socket.as_deref().map(Path::new);
    let Some(claimed) = claim(raw.as_deref(), env_socket, socket) else {
        return OwnPane::None;
    };
    let Some(id) = parse_terminal_id(claimed) else {
        return OwnPane::Doubted(Doubt {
            claimed: claimed.to_owned(),
            id: None,
            certainty: Certainty::Disproved,
            reason: "that is not a pane id".to_owned(),
            hook: false,
        });
    };
    check::run(socket, id)
}

/// What is wrong with the pane that the environment names, when the server at
/// `socket` itself says that this process is in `own`, or in none.
#[must_use]
pub fn disproved(socket: &Path, own: Option<u32>) -> Option<Doubt> {
    let raw = std::env::var(TERMINAL_ID_ENV).ok();
    let env_socket = std::env::var_os("PHUX_SOCKET");
    let claimed = claim(raw.as_deref(), env_socket.as_deref().map(Path::new), socket)?;
    let id = parse_terminal_id(claimed);
    if id.is_some() && id == own {
        return None;
    }
    Some(Doubt {
        claimed: id.map_or_else(|| claimed.to_owned(), |id| format!("@{id}")),
        id,
        certainty: Certainty::Disproved,
        reason: check::NOT_HERE.to_owned(),
        hook: false,
    })
}

/// The pane the environment names, unless `PHUX_SOCKET` puts it on another
/// server than the one at `socket`.
fn claim<'a>(raw: Option<&'a str>, env_socket: Option<&Path>, socket: &Path) -> Option<&'a str> {
    let here = env_socket
        .filter(|own| !own.as_os_str().is_empty())
        .is_none_or(|own| same_socket(own, socket));
    raw.filter(|raw| here && !raw.is_empty())
}

/// [`resolve`] on the server `PHUX_SOCKET`, or the profile, selects.
#[must_use]
pub fn resolve_ambient() -> OwnPane {
    resolve(&phux_config::socket::default_socket_path())
}

#[cfg(test)]
mod tests;
