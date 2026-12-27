//! The mailbox of a resource that hosts an agent.
//!
//! A kind that can run an agent adds [`AgentParent`] to its handle as a
//! companion, and the host reaches it with
//! `phux_resource::ResourceHandle::companion`
//! without naming that kind's engine. A resource without one hosts no agent.

use phux_protocol::wire::frame::ReportedAgentState;
use tokio::sync::{mpsc, oneshot};

/// Depth of an [`AgentParent`] mailbox.
pub const AGENT_PARENT_MAILBOX: usize = 64;

/// Whether the parent accepted a report; `Err` carries why not.
pub type ReportReply = oneshot::Sender<Result<(), String>>;

/// A request to the resource an agent runs in.
#[derive(Debug)]
pub enum AgentParentRequest {
    /// An agent just started here: its output begins at the cursor
    /// (`phux snapshot --since-agent`). No reply.
    AgentStarted,
    /// Feed the state of an agent's record stream into the detector at the
    /// `Stream` rank; `None` is the `session_end` retraction.
    ReportStreamState {
        /// The derived state, or `None` to withdraw the stream's claim.
        state: Option<ReportedAgentState>,
        /// Whether the detector accepted the evidence.
        reply: ReportReply,
    },
    /// Feed lifecycle-hook evidence into the detector.
    ReportState {
        /// Hook-reported state.
        state: ReportedAgentState,
        /// Whether `Blocked` and `Done` stand while no rule matches the screen.
        holds: bool,
        /// Whether the detector accepted the evidence.
        reply: ReportReply,
    },
    /// Someone typed there or answered: a hook report that holds is over. No
    /// reply.
    Answered,
    /// A program typed there or someone clicked, which may have been the
    /// answer: from now on a title that calls the agent busy ends a hook's
    /// `Blocked`. No reply.
    MaybeAnswered,
}

/// The sender half of a resource's agent mailbox: a handle companion.
#[derive(Debug, Clone)]
pub struct AgentParent {
    /// Requests to the resource's engine.
    pub mailbox: mpsc::Sender<AgentParentRequest>,
}
