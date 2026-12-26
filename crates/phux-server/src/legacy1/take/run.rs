//! A 1.x activation as a run.

use phux_core::activation::LaunchStage;
use phux_core::block::{Outcome, Run, RunState};
use phux_core::{Activation, ExecState, ExitOutcome};

use super::super::given::GENERATION;

/// The run an activation is. 1.x never checked that its parts agree; its
/// state decides.
pub(super) fn run(old: &Activation) -> Run {
    let outcome = outcome(old);
    let state = match old.state {
        ExecState::Starting => RunState::Starting,
        ExecState::Running => RunState::Running,
        ExecState::Stopping => RunState::Stopping,
        ExecState::Lost => RunState::Lost,
        ExecState::Completed | ExecState::Abandoned => RunState::Ended,
        ExecState::Failed => RunState::Failed,
    };
    Run {
        id: super::run_id(old.id),
        server: old.instance,
        generation: GENERATION,
        state,
        started: old.started,
        ended: outcome.is_some().then(|| old.ended.unwrap_or(old.started)),
        outcome: outcome.map(Into::into),
        proc: old.host_proc.map(Into::into),
        stop: None,
        why: None,
    }
}

/// How it ended, if it is over.
pub(in crate::legacy1) fn outcome(old: &Activation) -> Option<Outcome> {
    Some(match old.state {
        ExecState::Starting | ExecState::Running | ExecState::Stopping | ExecState::Lost => {
            return None;
        }
        // Someone gave up on it without seeing it end.
        ExecState::Abandoned => Outcome::Unobserved,
        ExecState::Failed => Outcome::NotStarted {
            stage: stage(old).to_owned(),
            errno: old.diagnostic.and_then(|diagnostic| diagnostic.errno),
        },
        ExecState::Completed => match old.outcome {
            None | Some(phux_core::Outcome::Unobserved) => Outcome::Unobserved,
            Some(phux_core::Outcome::Exit(ExitOutcome {
                signal: Some(signal),
                ..
            })) => Outcome::Signaled { signal },
            Some(phux_core::Outcome::Exit(ExitOutcome {
                status: Some(code), ..
            })) => Outcome::Exited { code },
            // It was seen to end, and not how.
            Some(phux_core::Outcome::Exit(_)) => Outcome::Finished { ok: false },
        },
    })
}

fn stage(old: &Activation) -> &'static str {
    match old.diagnostic.map(|diagnostic| diagnostic.stage) {
        Some(LaunchStage::Pty) => "pty",
        Some(LaunchStage::Spawn) => "spawn",
        Some(LaunchStage::Cwd) => "cwd",
        Some(LaunchStage::Exec) => "exec",
        Some(LaunchStage::Handshake) => "handshake",
        Some(LaunchStage::Engine) => "engine",
        // A restart found it still starting.
        None if old.outcome == Some(phux_core::Outcome::Unobserved) => "interrupted",
        None => "unknown",
    }
}
