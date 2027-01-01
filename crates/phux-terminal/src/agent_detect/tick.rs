//! One detector tick: identify the occupant, then derive and publish its state.

use std::os::fd::RawFd;
use std::time::Instant;

use tracing::trace;

use super::rules::Evaluation;
use super::{AgentDetector, AgentReport, DetectOutcome, DetectedState, regions, startup_grace};

/// What one look at the terminal says of its agent.
pub(super) struct Look {
    pub(super) state: DetectedState,
    visible_idle: bool,
    pub(super) seen: Seen,
}

/// Where a look has its state from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen {
    /// The scan was skipped, so the last one holds.
    Again,
    /// No rule matched.
    Nothing,
    /// A rule for the screen.
    Screen,
    /// A rule for what is said beside the screen.
    Aside,
}

impl Look {
    const fn again(state: DetectedState) -> Self {
        Self {
            state,
            visible_idle: false,
            seen: Seen::Again,
        }
    }

    /// FAIL SAFE: no state-bearing rule matched => Idle, never Blocked.
    fn of(evaluation: &Evaluation) -> Self {
        Self {
            state: evaluation.state.unwrap_or(DetectedState::Idle),
            visible_idle: evaluation.visible_idle,
            seen: match evaluation.state {
                None => Seen::Nothing,
                Some(_) if evaluation.is_aside => Seen::Aside,
                Some(_) => Seen::Screen,
            },
        }
    }

    /// An idle that a rule said is not the fail-safe idle, which
    /// `screen_may_publish` treats differently.
    const fn is_matched(&self) -> bool {
        matches!(self.seen, Seen::Screen | Seen::Aside)
    }
}

impl AgentDetector {
    /// One detector tick (test entry; see [`Self::tick_for_pane`]). `screen`
    /// is `None` when [`Self::wants_screen`] skipped the scan.
    #[cfg(test)]
    pub(crate) fn tick(
        &mut self,
        now: Instant,
        master_fd: Option<RawFd>,
        title: &str,
        progress: &str,
        screen: Option<&[String]>,
    ) -> DetectOutcome {
        self.tick_for_pane(now, master_fd, None, title, progress, screen)
    }

    /// Production tick with the pane's original child pid, used to distinguish
    /// that shell from another foreground job.
    pub(crate) fn tick_for_pane(
        &mut self,
        now: Instant,
        master_fd: Option<RawFd>,
        pane_child_pid: Option<i32>,
        title: &str,
        progress: &str,
        screen: Option<&[String]>,
    ) -> DetectOutcome {
        // 0. Rank: a live `AgentSession` child outranks the screen
        //   . Read once so every step agrees.
        let live_session = self.live_session_active();
        if self.live_session_held && !live_session {
            // The session ended: the store holds the stream's last word, so
            // re-arm one republish from the screen.
            self.invalidate_published();
            self.stream_state = None;
        }
        self.live_session_held = live_session;

        // 1. Identity.
        if let Some(outcome) = self.maybe_identify(now, master_fd, pane_child_pid) {
            return outcome;
        }
        let Some(kind) = self.identified_kind().map(str::to_owned) else {
            return DetectOutcome::Quiet;
        };

        // A hook that beat identity publishes once the process resolves,
        // but only within `HOOK_IDENTITY_GRACE`.
        if let Some(state) = self.take_pending_hook(now) {
            let report = AgentReport {
                name: self.manifest_name(&kind),
                kind,
                state,
            };
            self.pending_idle = None;
            self.current = Some(state);
            self.published = Some(report.clone());
            return DetectOutcome::Publish(report);
        }

        // 2. Startup grace, anchored at identification.
        let anchor = self
            .identified
            .as_ref()
            .map_or(self.started, |agent| agent.at);
        if now < anchor + startup_grace() {
            // A screen that was read for this tick is read once more after it.
            self.current = None;
            return DetectOutcome::Quiet;
        }

        let Some(manifest) = self.rules.manifest(&kind) else {
            return DetectOutcome::Quiet;
        };
        let name = manifest.name.clone();

        // 3. Derive.
        let look = match (screen, self.current) {
            // Nothing ever derived and no scan: hold. Guessing `idle` here
            // would latch, since `wants_screen` would then never scan.
            (None, None) => return DetectOutcome::Quiet,
            (None, Some(state)) => Look::again(state),
            (Some(lines), _) => {
                let evaluation = manifest.evaluate(&regions::Screen {
                    title,
                    progress,
                    lines,
                });
                if evaluation.freeze {
                    // A pager or picker carries no state.
                    trace!(%kind, "agent-detect: screen carries no state; frozen");
                    return self.stay();
                }
                trace!(
                    %kind,
                    matched = evaluation.matched.as_deref().unwrap_or("<none>"),
                    visible_idle = evaluation.visible_idle,
                    "agent-detect: derived",
                );
                Look::of(&evaluation)
            }
        };

        // 3b. What a hook said may outlast this.
        if !self.held.ends_with(&look, now) {
            return self.stay();
        }

        // 4. Asymmetric hysteresis.
        let derived = look.state;
        let publishable = match derived {
            DetectedState::Blocked | DetectedState::Working | DetectedState::Done => {
                self.pending_idle = None;
                true
            }
            DetectedState::Idle => self.settle_idle(now, look.visible_idle),
        };
        self.current = Some(derived);
        if !publishable {
            return DetectOutcome::Quiet;
        }

        // 4b. Precedence: with a live child, the screen may
        //     not publish `working`/`blocked`/`done`, and its `idle` only per
        //     `screen_may_publish`. `published` is not advanced by a
        //     suppressed write.
        if live_session && !self.screen_may_publish(derived, look.is_matched()) {
            trace!(
                %kind,
                ?derived,
                seen = ?look.seen,
                stream = ?self.stream_state,
                "agent-detect: a live agent session outranks the screen; not publishing",
            );
            return DetectOutcome::Quiet;
        }

        // 5. Edge filter.
        let report = AgentReport {
            kind,
            name,
            state: derived,
        };
        if self.published.as_ref() == Some(&report) {
            return DetectOutcome::Quiet;
        }
        self.published = Some(report.clone());
        DetectOutcome::Publish(report)
    }
}
