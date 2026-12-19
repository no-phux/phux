//! The bounded, privacy-safe failure chronology of the `OpenCode` lane.
//!
//! A timeout's evidence must not look like a causal explanation when it is
//! only a late observation: the app may finish the visible journey while the
//! host is already taking the failure screenshot. This module records what
//! the host actually waited for and what the app last wrote, twice at most:
//! before the screenshot (the failure and the receipt wait) and after it (the
//! current stage and model-call count). The file is `UNVALIDATED` evidence;
//! it is never a success criterion and never replaces the original error.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Mutex;

use crate::ios::qualify::lane::Lane;

use super::Call;

/// The receipt budget whose strictness this repair must not change.
pub(crate) const BUDGET_MS: u64 = 90_000;
/// The same budget in the UTC-millisecond domain of the evidence fields.
const BUDGET_UNIX_MS: i64 = 90_000;
/// How long past the budget a slow host may take to connect the app: the
/// journey budget starts at the app's first applied topology, and this caps
/// the whole wait so an app that never connects still fails.
pub(crate) const CONNECT_GRACE_MS: u64 = 120_000;
const CAP_UNIX_MS: i64 = 210_000;
/// The one bounded file this module writes, and only on failure.
pub(crate) const FILE: &str = "opencode-failure-chronology.json";

const CLOCK_NOTE: &str = "receipt_wait.elapsed_monotonic_ms is host monotonic; unix_ms fields are \
    wall-clock UTC (never ZIP DOS mtime). first_send_budget compares host wall-clock deadline \
    against app wall-clock first_send_unix_ms; before_wait_start can reflect valid app progress \
    while blocking simctl launch has not yet returned or cross-process wall-clock projection \
    differences.";

/// The exact journey step names, the only accepted stage text: the direct
/// journey, the in-app launch/resume pass, and the relaunched reconnect pass.
const STAGES: [&str; 30] = [
    "sessions",
    "prompt",
    "send",
    "reply",
    "questionSend",
    "questionAwait",
    "questionPick",
    "questionSubmit",
    "stopSend",
    "stopWait",
    "stopSettling",
    "launch",
    "launchBack",
    "launchPress",
    "launchTimeline",
    "launchReturn",
    "launchRows",
    "resumeOriginal",
    "resumedTimeline",
    "mixedTerminal",
    "mixedTerminalWait",
    "mixedBack",
    "mixedRows",
    "mixedTimeline",
    "done",
    "resumeSessions",
    "resumeLaunchedTimeline",
    "resumeBack",
    "resumeOriginalTimeline",
    "resumeDone",
];
/// The only accepted warning text.
const WARNINGS: [&str; 2] = ["unconfirmed", "refused"];

/// Which part of the receipt wait ran out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Expired {
    /// The app connected, then spent the whole journey budget.
    Journey,
    /// The app connected too late for its budget to fit under the cap.
    Cap,
    /// The app never applied a topology before the cap.
    NeverConnected,
}

impl Expired {
    /// Host monotonic seconds: the wait began at `started`, the app's trace
    /// first showed an applied topology at `connected`, and it is `now`.
    pub(crate) fn at(started: f64, connected: Option<f64>, now: f64) -> Option<Self> {
        let secs = |ms: u64| std::time::Duration::from_millis(ms).as_secs_f64();
        if let Some(at) = connected
            && now >= at + secs(BUDGET_MS)
        {
            return Some(Self::Journey);
        }
        let capped = now >= started + secs(BUDGET_MS + CONNECT_GRACE_MS);
        let reason = if connected.is_some() {
            Self::Cap
        } else {
            Self::NeverConnected
        };
        capped.then_some(reason)
    }

    /// Which part ran out, for the failure text.
    pub(crate) const fn reason(self) -> &'static str {
        match self {
            Self::Journey => "the 90 s journey budget ran out after the app connected",
            Self::Cap => "the 210 s overall cap ran out before the journey budget did",
            Self::NeverConnected => "the app never connected within the 210 s overall cap",
        }
    }
}

/// How the strict receipt wait ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    Timeout,
    AppError,
    /// The app-liveness query failed; this does not prove the process exited.
    LivenessCheckFailed,
    ReceiptReceived,
}

/// One host receipt wait, timed by the monotonic clock.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct Wait {
    budget_ms: u64,
    started_unix_ms: i64,
    /// When the host first saw the app's applied topology, if it did.
    connected_unix_ms: Option<i64>,
    deadline_unix_ms: i64,
    ended_unix_ms: i64,
    /// True only when the host's own wall clock ended before it started.
    wall_clock_stepped_back: bool,
    elapsed_monotonic_ms: u64,
    outcome: Outcome,
}

impl Wait {
    pub(crate) fn new(
        started_unix_ms: i64,
        ended_unix_ms: i64,
        elapsed_seconds: f64,
        outcome: Outcome,
    ) -> Self {
        let elapsed_monotonic_ms = std::time::Duration::try_from_secs_f64(elapsed_seconds.max(0.0))
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
            });
        Self {
            budget_ms: BUDGET_MS,
            started_unix_ms,
            connected_unix_ms: None,
            deadline_unix_ms: started_unix_ms.saturating_add(BUDGET_UNIX_MS),
            ended_unix_ms,
            wall_clock_stepped_back: ended_unix_ms < started_unix_ms,
            elapsed_monotonic_ms,
            outcome,
        }
    }

    /// The journey deadline runs from `connected`; without it, only the cap.
    pub(crate) fn connected(mut self, connected: Option<i64>) -> Self {
        let cap = self.started_unix_ms.saturating_add(CAP_UNIX_MS);
        self.connected_unix_ms = connected;
        self.deadline_unix_ms =
            connected.map_or(cap, |at| at.saturating_add(BUDGET_UNIX_MS).min(cap));
        self
    }
}

/// How the app's first send relates to the host's receipt wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BudgetStatus {
    Missing,
    BeforeWaitStart,
    WithinWindow,
    AfterDeadline,
}

/// The signed distance from the app's first send to the host deadline.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct Budget {
    status: BudgetStatus,
    first_send_unix_ms: Option<i64>,
    remaining_budget_ms_at_first_send: Option<i64>,
}

impl Budget {
    const fn read(wait: Option<&Wait>, first_send_unix_ms: Option<i64>) -> Self {
        let (Some(wait), Some(first_send)) = (wait, first_send_unix_ms) else {
            return Self {
                status: BudgetStatus::Missing,
                first_send_unix_ms: None,
                remaining_budget_ms_at_first_send: None,
            };
        };
        let remaining = wait.deadline_unix_ms.saturating_sub(first_send);
        let status = if first_send < wait.started_unix_ms {
            BudgetStatus::BeforeWaitStart
        } else if first_send > wait.deadline_unix_ms {
            BudgetStatus::AfterDeadline
        } else {
            BudgetStatus::WithinWindow
        };
        Self {
            status,
            first_send_unix_ms: Some(first_send),
            remaining_budget_ms_at_first_send: Some(remaining),
        }
    }
}

/// Whether the app's last stage document could be read and trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StageStatus {
    Present,
    Missing,
    Malformed,
    Unavailable,
}

/// The sanitized app stage: allowlisted names only, never arbitrary text.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct StageSnapshot {
    status: StageStatus,
    stage: Option<&'static str>,
    frames: Option<u64>,
    stage_entered_unix_ms: Option<i64>,
    first_send_unix_ms: Option<i64>,
    first_send_warning: Option<&'static str>,
    warning_unix_ms: Option<i64>,
}

/// The exact stage document the app writes; any other shape is malformed.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStage {
    schema: u64,
    stage: String,
    frames: u64,
    #[serde(default)]
    stage_entered_unix_ms: Option<i64>,
    #[serde(default)]
    first_send_unix_ms: Option<i64>,
    #[serde(default)]
    first_send_warning: Option<String>,
    #[serde(default)]
    warning_unix_ms: Option<i64>,
}

impl StageSnapshot {
    fn read(documents: Option<&Path>) -> Self {
        let Some(documents) = documents else {
            return Self::empty(StageStatus::Unavailable);
        };
        let path = documents.join("rune-opencode-stage.json");
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Self::empty(StageStatus::Missing);
            }
            Err(_) => return Self::empty(StageStatus::Unavailable),
        };
        let Ok(raw) = serde_json::from_slice::<RawStage>(&bytes) else {
            return Self::empty(StageStatus::Malformed);
        };
        let Some(stage) = STAGES.iter().copied().find(|name| *name == raw.stage) else {
            return Self::empty(StageStatus::Malformed);
        };
        let warning = match raw.first_send_warning.as_deref() {
            None => None,
            Some(warning) => match WARNINGS.iter().copied().find(|name| *name == warning) {
                Some(warning) => Some(warning),
                None => return Self::empty(StageStatus::Malformed),
            },
        };
        if raw.schema != 1 {
            return Self::empty(StageStatus::Malformed);
        }
        Self {
            status: StageStatus::Present,
            stage: Some(stage),
            frames: Some(raw.frames),
            stage_entered_unix_ms: raw.stage_entered_unix_ms,
            first_send_unix_ms: raw.first_send_unix_ms,
            first_send_warning: warning,
            warning_unix_ms: raw.warning_unix_ms,
        }
    }

    const fn empty(status: StageStatus) -> Self {
        Self {
            status,
            stage: None,
            frames: None,
            stage_entered_unix_ms: None,
            first_send_unix_ms: None,
            first_send_warning: None,
            warning_unix_ms: None,
        }
    }
}

/// Whether the loopback model's call log could be counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CallsStatus {
    Ok,
    Poisoned,
    Unavailable,
}

/// A count only: never prompt, reply or answer text.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct ModelCalls {
    status: CallsStatus,
    count: Option<usize>,
}

impl ModelCalls {
    /// A poisoned or absent log is `null`, never a misleading `0`.
    pub(crate) fn read(calls: Option<&Mutex<Vec<Call>>>) -> Self {
        let count = |status| Self {
            status,
            count: None,
        };
        calls.map_or_else(
            || count(CallsStatus::Unavailable),
            |calls| {
                calls.lock().map_or_else(
                    |_| count(CallsStatus::Poisoned),
                    |calls| Self {
                        status: CallsStatus::Ok,
                        count: Some(calls.len()),
                    },
                )
            },
        )
    }
}

/// One bounded observation of the app's stage and the model's call count.
#[derive(Clone, Copy, Debug, serde::Serialize)]
struct Snapshot {
    captured_unix_ms: i64,
    stage: StageSnapshot,
    model_calls: ModelCalls,
}

/// Post-screenshot state, including whether the screenshot was retained.
#[derive(Clone, Copy, Debug, serde::Serialize)]
struct After {
    captured_unix_ms: i64,
    screenshot_exists: bool,
    stage: StageSnapshot,
    model_calls: ModelCalls,
}

/// The whole `UNVALIDATED` failure chronology.
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct Chronology {
    schema: u32,
    status: &'static str,
    clock_note: &'static str,
    receipt_wait: Option<Wait>,
    first_send_budget: Budget,
    before_screenshot: Snapshot,
    after_screenshot: Option<After>,
}

impl Chronology {
    fn before(lane: &Lane) -> Self {
        let stage = StageSnapshot::read(lane.documents.as_deref());
        Self {
            schema: 1,
            status: "UNVALIDATED",
            clock_note: CLOCK_NOTE,
            receipt_wait: lane.opencode_receipt_wait,
            first_send_budget: Budget::read(
                lane.opencode_receipt_wait.as_ref(),
                stage.first_send_unix_ms,
            ),
            before_screenshot: Snapshot {
                captured_unix_ms: lane.host.clock.wall_unix_ms(),
                stage,
                model_calls: lane.model_calls(),
            },
            after_screenshot: None,
        }
    }

    fn after(lane: &Lane, before: &Self, screenshot_exists: bool) -> Self {
        Self {
            after_screenshot: Some(After {
                captured_unix_ms: lane.host.clock.wall_unix_ms(),
                screenshot_exists,
                stage: StageSnapshot::read(lane.documents.as_deref()),
                model_calls: lane.model_calls(),
            }),
            ..before.clone()
        }
    }

    /// Best-effort: a write failure must never mask the original failure.
    fn write(&self, out: &Path) {
        let Ok(mut written) = serde_json::to_vec_pretty(self) else {
            return;
        };
        written.push(b'\n');
        let _ = fs::write(out.join(FILE), written);
    }
}

impl Lane {
    /// Record the failure and the receipt wait before the screenshot is
    /// taken. A lane without an `OpenCode` journey writes nothing.
    pub(crate) fn record_opencode_failure_before_screenshot(&mut self) {
        if self.opencode_bin.is_none() {
            return;
        }
        let chronology = Chronology::before(self);
        chronology.write(&self.out);
        self.opencode_failure = Some(chronology);
    }

    /// Add the post-screenshot timestamp, stage and call count. Never a
    /// second independent file, and never a replacement of the first capture.
    pub(crate) fn record_opencode_failure_after_screenshot(&mut self) {
        let Some(before) = self.opencode_failure.take() else {
            return;
        };
        let screenshot_exists = self.out.join("ios-native-failure.png").is_file();
        let chronology = Chronology::after(self, &before, screenshot_exists);
        chronology.write(&self.out);
        self.opencode_failure = Some(chronology);
    }

    fn model_calls(&self) -> ModelCalls {
        self.journey
            .as_ref()
            .map_or_else(|| ModelCalls::read(None), super::Fixture::call_count)
    }
}
