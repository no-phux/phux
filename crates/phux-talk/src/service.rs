//! The server that an agent in a terminal uses.

use thiserror::Error;

/// Where the agent's own server is found. It holds no password and prints no
/// secret: the file that has it is read for each connection anew, as that
/// server writes another one when it starts again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Service {}

impl Service {
    /// The one that `provider` uses, which runs in the process group `leader`
    /// of a terminal. That it is not up now is no reason to refuse it.
    ///
    /// This reads files and the table of processes, and blocks meanwhile. Two
    /// that are found for the same program are equal.
    ///
    /// # Errors
    ///
    /// [`NoService`] says which.
    pub const fn of(_provider: &str, _leader: i32) -> Result<Self, NoService> {
        Err(NoService::NoApi)
    }
}

/// Why there is no server to talk with. It says why to a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NoService {
    /// phux knows no way to talk with this agent.
    #[error("phux can only show this agent in its terminal")]
    NoApi,
    /// Another program has the terminal, or nobody can say which.
    #[error("the agent is not in front in its terminal")]
    NotInFront,
    /// It runs with a server of its own, which nobody else finds.
    #[error("this agent was started with a server of its own; start it without that to chat here")]
    Private,
}
