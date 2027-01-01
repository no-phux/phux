//! Enrollment shares the opt-in connection capture, not its consumer task scope.
use phux_dial::DialError;
use phux_dial::enroll::{EnrollDial, EnrollPhase, enroll_observed};
use phux_protocol::enroll::Request;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::CODE_MAY_BE_USED;
use crate::connection::AttemptTrace;

/// The ceiling on waiting for the reply once the request is sent. By then
/// the server holds the ticket and is issuing (locks, fsyncs and signing,
/// seconds on a loaded host); quitting at the dial budget would consume the
/// ticket and throw its certificate away. A server that vanishes instead is
/// caught by the connection's keep-alive and idle timeout, well within this.
pub(super) const REPLY_WAIT: Duration = Duration::from_secs(60);

pub(super) struct EnrollmentTrace(AttemptTrace);

impl EnrollmentTrace {
    pub(super) fn new() -> Self {
        let trace = Self(AttemptTrace::new(AttemptTrace::connection(), 1));
        trace.record("attempt_started");
        trace
    }

    pub(super) fn record(&self, phase: &'static str) {
        self.0.record(phase);
    }

    pub(super) fn finish(&self, succeeded: bool) {
        self.record(if succeeded {
            "enroll_succeeded"
        } else {
            "enroll_failed"
        });
    }

    pub(super) async fn exchange(
        &self,
        name: &str,
        dial: &EnrollDial,
        request: &Request,
    ) -> Result<String, String> {
        let (sent, exposed) = (AtomicBool::new(false), AtomicBool::new(false));
        let exchanged = enroll_observed(dial, request, |phase| {
            match phase {
                EnrollPhase::Write => exposed.store(true, Ordering::Relaxed),
                EnrollPhase::Read => sent.store(true, Ordering::Relaxed),
                _ => {}
            }
            self.record(dial_phase(phase));
        });
        self.wait(name, crate::dial::DIAL_TIMEOUT, &sent, &exposed, exchanged)
            .await
    }

    /// The enrollment exchange over an iroh endpoint. Finding the server by
    /// key, punching through, or falling back to a relay can take the iroh
    /// dial's own bound; the exchange then gets the usual one.
    #[cfg(feature = "iroh")]
    pub(super) async fn exchange_iroh(
        &self,
        name: &str,
        dial: &phux_dial::iroh::IrohDial,
        request: &Request,
    ) -> Result<String, String> {
        self.record("enroll_connect");
        // Reaching the server reports no phase: the whole budget stays fixed,
        // with room for a `phux pair --confirm` hold.
        let budget = dial.timeout + crate::dial::DIAL_TIMEOUT + phux_dial::enroll::CONFIRM_WAIT;
        let (sent, exposed) = (AtomicBool::new(false), AtomicBool::new(false));
        let exchanged = phux_dial::iroh::enroll_observed(dial, request, |phase| {
            if phase == EnrollPhase::Write {
                exposed.store(true, Ordering::Relaxed);
            }
        });
        Box::pin(self.wait(name, budget, &sent, &exposed, exchanged)).await
    }

    /// `budget` bounds reaching the server and handing it the request; once
    /// `sent` says the request went out, the reply gets [`REPLY_WAIT`] more.
    /// Once `exposed` says any of it may have gone out, every error but a
    /// refusal adds [`CODE_MAY_BE_USED`].
    async fn wait(
        &self,
        name: &str,
        budget: Duration,
        sent: &AtomicBool,
        exposed: &AtomicBool,
        exchanged: impl std::future::Future<Output = Result<String, DialError>>,
    ) -> Result<String, String> {
        let mut exchanged = std::pin::pin!(exchanged);
        let outcome = match tokio::time::timeout(budget, &mut exchanged).await {
            Err(_) if sent.load(Ordering::Relaxed) => tokio::time::timeout(REPLY_WAIT, exchanged)
                .await
                .map_err(|_| budget + REPLY_WAIT),
            Err(_) => Err(budget),
            Ok(result) => Ok(result),
        };
        let worded = |why: String| {
            if exposed.load(Ordering::Relaxed) {
                format!("{why}; {CODE_MAY_BE_USED}")
            } else {
                why
            }
        };
        match outcome {
            Err(waited) => {
                self.record("enroll_deadline");
                Err(worded(crate::dial::timed_out(name, waited)))
            }
            Ok(Err(error)) => {
                self.record(error_phase(&error));
                let message = crate::dial::dial_message(name, &error);
                Err(match error {
                    DialError::AuthRefused(_) => message,
                    _ => worded(message),
                })
            }
            Ok(Ok(chain)) => Ok(chain),
        }
    }
}

const fn dial_phase(phase: EnrollPhase) -> &'static str {
    match phase {
        EnrollPhase::Prepare => "enroll_prepare",
        EnrollPhase::Connect => "enroll_connect",
        EnrollPhase::RelayConnect => "enroll_relay_connect",
        EnrollPhase::OpenStream => "enroll_open_stream",
        EnrollPhase::Write => "enroll_write",
        EnrollPhase::Read => "enroll_read",
        EnrollPhase::Drain => "enroll_drain",
        EnrollPhase::Decode => "enroll_decode",
    }
}

const fn error_phase(error: &DialError) -> &'static str {
    match error {
        DialError::AuthRefused(_) => "enroll_refused",
        DialError::AuthorityChanged(_) => "enroll_authority_changed",
        DialError::Unreachable(_) => "enroll_unreachable",
        DialError::Stalled(_) => "enroll_stalled",
        DialError::Io(_) | DialError::Connect(_) => "enroll_exchange_failed",
    }
}

#[cfg(test)]
mod tests;
