//! Poll an authority's durable level state. No live-handle rebinding or shell I/O.

use phux_protocol::api::{ExecutionObservation, ExecutionState};

pub(crate) fn observation(
    activation: phux_protocol::wire::frame::ActivationInfo,
) -> ExecutionObservation {
    use phux_protocol::{
        api::ExecutionOutcome,
        wire::frame::{ExecState, Outcome},
    };
    let state = match activation.state {
        ExecState::Starting => ExecutionState::Starting,
        ExecState::Running => ExecutionState::Running,
        ExecState::Stopping => ExecutionState::Stopping,
        ExecState::Completed => ExecutionState::Completed,
        ExecState::Failed => ExecutionState::Failed,
        ExecState::Lost => ExecutionState::Lost,
        ExecState::Abandoned => ExecutionState::Abandoned,
        ExecState::Unknown(_) => ExecutionState::Unknown,
    };
    let outcome = activation.outcome.map(|outcome| match outcome {
        Outcome::Exited(code) => ExecutionOutcome::Exited { code },
        Outcome::Signaled(signal) => ExecutionOutcome::Signaled { signal },
        _ => ExecutionOutcome::Unobserved,
    });
    ExecutionObservation {
        activation: activation.id.get(),
        instance: phux_protocol::ids::hex16(activation.instance.as_bytes()),
        state,
        outcome,
        diagnostic: activation.diagnostic,
        persistence_pending: activation.persistence_pending,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_protocol::{
        api::{ExecutionOutcome, ExecutionRef},
        caps::ServerFeatureExt,
        ids::hex16,
        wire::frame::{Command, FrameKind, SessionLifetime},
    };

}
