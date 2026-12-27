//! Startup reconciliation (ADR-0162 §5): what became of each activation a
//! previous server run left live.
//!
//! [`decide`] is pure: given the recorded state and [`ProcIdentity`] and
//! what the OS says now, it returns a [`Verdict`]. The shim around it
//! ([`observe`], [`boot_id`], [`proc_identity`]) asks the OS.
//! [`crate::ServerState::reconcile`] commits the verdicts as executor
//! reports. Nothing is ever relaunched here.

#[cfg(test)]
mod tests {
    use super::*;

    const BOOT: [u8; 16] = [7; 16];

    const fn recorded(start_raw: u64) -> ProcIdentity {
        ProcIdentity {
            pid: 4242,
            pgid: 4242,
            start_raw,
            boot_id: BOOT,
        }
    }

    /// The probe a case expects: `None` must never be called.
    fn probe(expected: Option<Observed>) -> impl FnOnce(i32) -> Observed {
        move |pid| {
            assert_eq!(pid, 4242);
            expected.expect("must not probe")
        }
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "a probed case; `None` is a case that must not probe"
    )]
    const fn seen(alive: bool, start_raw: Option<u64>) -> Option<Observed> {
        Some(Observed { alive, start_raw })
    }

    /// Each recorded activation and what the restart concludes about it.
    #[test]
    fn decide_reads_each_recorded_activation() {
        let other_boot = Some([8; 16]);
        #[rustfmt::skip]
        let cases = [
            ("vouched", ExecState::Running, true, Some(recorded(1)), Some(BOOT), None, Verdict::Keep),
            ("settled", ExecState::Completed, false, Some(recorded(1)), Some(BOOT), None, Verdict::Keep),
            ("gone pid", ExecState::Running, false, Some(recorded(1)), Some(BOOT), seen(false, None), Verdict::Unobserved),
            ("reused pid", ExecState::Running, false, Some(recorded(1)), Some(BOOT), seen(true, Some(2)), Verdict::Unobserved),
            ("another boot, no probe", ExecState::Running, false, Some(recorded(1)), other_boot, None, Verdict::Unobserved),
            ("matching live process", ExecState::Running, false, Some(recorded(1)), Some(BOOT), seen(true, Some(1)), Verdict::Lost),
            ("live pid but unreadable start", ExecState::Running, false, Some(recorded(1)), Some(BOOT), seen(true, None), Verdict::Lost),
            ("boot probe unavailable", ExecState::Stopping, false, Some(recorded(1)), None, None, Verdict::Lost),
            ("lost identity still uncertain", ExecState::Lost, false, Some(recorded(1)), Some(BOOT), seen(true, None), Verdict::Keep),
            ("lost again: a second restart changes nothing", ExecState::Lost, false, Some(recorded(1)), Some(BOOT), seen(true, Some(1)), Verdict::Keep),
            ("lost, then ended", ExecState::Lost, false, Some(recorded(1)), Some(BOOT), seen(false, None), Verdict::Unobserved),
            ("launch without durable start evidence", ExecState::Starting, false, None, Some(BOOT), None, Verdict::Lost),
            ("running without durable process identity", ExecState::Running, false, None, Some(BOOT), None, Verdict::Lost),
            ("already unresolved with no identity", ExecState::Lost, false, None, Some(BOOT), None, Verdict::Keep),
        ];
        for (label, state, vouched, identity, boot, observed, want) in cases {
            assert_eq!(
                decide(state, vouched, identity, boot, probe(observed)),
                want,
                "{label}"
            );
        }
    }
}
