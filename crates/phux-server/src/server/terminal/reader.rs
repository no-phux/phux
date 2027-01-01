//! Which program reads what is typed into a terminal. A shell would run what is
//! meant for an agent.

use std::sync::{Arc, Mutex};

use phux_core::process::{AgentInFront, ForegroundProcess, TerminalProcessState};
use phux_terminal_api::actor::{ProcessFacetRequest, TerminalHandle};
use tokio::sync::oneshot;

use super::lock;

/// What has the terminal now, or `None` when nobody can say.
async fn front(terminal: &TerminalHandle) -> Option<TerminalProcessState> {
    let (reply, process) = oneshot::channel();
    let asked = terminal.process.send(ProcessFacetRequest { reply }).await;
    asked.ok().and(process.await.ok())
}

/// The agent that has the terminal, or `None` when it is any other program or
/// nobody can say.
pub(super) async fn agent_in_front(terminal: &TerminalHandle) -> Option<AgentInFront> {
    front(terminal).await?.agent
}

/// The process group that has the terminal, or `None` when nobody can say.
pub(super) async fn leader(terminal: &TerminalHandle) -> Option<i32> {
    Some(front(terminal).await?.foreground?.pgid)
}

/// The program that says itself what it is, as it was when it said so.
#[derive(Debug, Clone, Default)]
pub(super) struct Speaker(Arc<Mutex<Option<(String, ForegroundProcess)>>>);

impl Speaker {
    /// It says that it is `name`, or nothing any more.
    pub(super) async fn says(&self, terminal: &TerminalHandle, name: Option<String>) {
        let front = front(terminal).await.filter(|front| !front.shell_in_front);
        let process = front.and_then(|front| front.foreground);
        *lock(&self.0) = name.zip(process);
    }

    /// Whether the program called `name` reads there: an agent that phux knows
    /// and that takes keys, or the very one that says so of itself.
    pub(super) async fn is(&self, terminal: &TerminalHandle, name: &str) -> bool {
        let Some(front) = front(terminal).await else {
            return false;
        };
        let is_known = front.agent_name.as_deref() == Some(name)
            && front.agent.is_some_and(|agent| agent.reads_keys);
        is_known || self.is_same(name, front.foreground.as_ref())
    }

    fn is_same(&self, name: &str, front: Option<&ForegroundProcess>) -> bool {
        let process = |of: &ForegroundProcess| (of.pgid, of.start_ms);
        let said = lock(&self.0);
        said.as_ref()
            .zip(front)
            .is_some_and(|((is, by), front)| is == name && process(by) == process(front))
    }
}
