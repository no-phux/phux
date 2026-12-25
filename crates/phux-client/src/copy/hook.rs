//! What a debug build lets a test do to a copy.

use std::io::Write as _;
use std::path::PathBuf;

/// Debug-build knobs. Unset, or in a release build, they do nothing: a copy
/// never drops itself and never writes a trace.
pub(super) struct TestHook {
    fail_after_acks: Option<u64>,
    lose_ack: bool,
    lost: bool,
    acks: u64,
    dropped: bool,
    trace: Option<PathBuf>,
}

impl TestHook {
    pub(super) fn from_env() -> Self {
        if !cfg!(debug_assertions) {
            return Self {
                fail_after_acks: None,
                lose_ack: false,
                lost: false,
                acks: 0,
                dropped: false,
                trace: None,
            };
        }
        Self {
            fail_after_acks: std::env::var("PHUX_TEST_CP_FAIL_AFTER_ACKS")
                .ok()
                .and_then(|value| value.parse().ok()),
            lose_ack: std::env::var_os("PHUX_TEST_CP_LOSE_ACK").is_some(),
            lost: false,
            acks: 0,
            dropped: false,
            trace: std::env::var_os("PHUX_TEST_CP_TRACE").map(PathBuf::from),
        }
    }

    /// `true` once, after a `PUT_FILE` acknowledgement the caller has not
    /// recorded yet, so the resend looks like that acknowledgement was lost.
    pub(super) const fn take_lost_ack(&mut self) -> bool {
        if !self.lose_ack || self.lost {
            return false;
        }
        self.lost = true;
        self.dropped = true;
        true
    }

    pub(super) fn on_ack(&mut self, offset: u64) {
        self.acks = self.acks.saturating_add(1);
        self.line(&format!("ack {offset}"));
    }

    /// `true` once, after the configured acknowledgement, so the caller
    /// drops the connection and resumes from that offset.
    pub(super) fn take_drop(&mut self) -> bool {
        if self.dropped {
            return false;
        }
        if self.fail_after_acks == Some(self.acks) {
            self.dropped = true;
            return true;
        }
        false
    }

    pub(super) fn note_backoff(&self) {
        self.line("backoff");
    }

    pub(super) fn note_reuse(&self) {
        self.line("reuse");
    }

    pub(super) fn note_resume(&self, offset: u64) {
        if self.dropped {
            self.line(&format!("resume {offset}"));
        }
    }

    fn line(&self, text: &str) {
        let Some(path) = &self.trace else {
            return;
        };
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{text}");
        }
    }
}
