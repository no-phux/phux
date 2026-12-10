use super::*;
use crate::test_trace::Recorded;
use std::sync::Arc;

struct RefusingSigner {
    point: Vec<u8>,
}

impl super::super::DeviceSigner for RefusingSigner {
    fn public_point(&self) -> Vec<u8> {
        self.point.clone()
    }
    fn sign(&self, _: &[u8]) -> Result<Vec<u8>, String> {
        Err("private-key-error-sentinel".to_owned())
    }
}

#[test]
fn invalid_public_keys_and_refused_csr_signing_leave_distinct_last_phases() {
    use super::super::DeviceSigner as _;
    let software = super::super::SoftwareSigner::generate();
    for (point, last_phase) in [
        (vec![2; 33], "enroll_public_key"),
        (software.public_point(), "enroll_csr"),
    ] {
        let recorded = Recorded::default();
        let _guard = tracing::subscriber::set_default(recorded.clone());
        let mut target = crate::connection::Target::quic("127.0.0.1:1");
        target.authority.ca = Some("ab".repeat(32));
        let result = super::super::enroll_target_blocking(
            &target,
            &"cd".repeat(32),
            Arc::new(RefusingSigner { point }),
        );
        assert!(result.is_err());
        let phases = recorded.phases();
        assert_eq!(&phases[phases.len() - 2..], [last_phase, "enroll_failed"]);
        assert!(!phases.iter().any(|phase| phase == "enroll_prepare"));
        assert!(!recorded.leaks_private());
    }
}

#[test]
fn blocking_enrollment_records_setup_failures_without_a_consumer_scope_or_payloads() {
    let recorded = Recorded::default();
    let _guard = tracing::subscriber::set_default(recorded.clone());
    let target = crate::connection::Target::quic("private-endpoint-sentinel");
    let error = super::super::enroll_target_blocking(
        &target,
        "private-ticket-sentinel",
        Arc::new(super::super::SoftwareSigner::generate()),
    )
    .unwrap_err();
    assert!(error.contains("ticket"));
    assert_eq!(
        recorded.phases(),
        [
            "attempt_started",
            "enroll_runtime",
            "enroll_validate",
            "enroll_failed",
        ]
    );
    let rows = recorded.rows();
    assert!(rows.iter().all(|row| row.as_object().unwrap().len() == 4));
    assert!(!recorded.leaks_private());
}

#[tokio::test(start_paused = true)]
async fn the_existing_outer_deadline_is_typed_before_error_wording() {
    let recorded = Recorded::default();
    let _guard = tracing::subscriber::set_default(recorded.clone());
    let trace = EnrollmentTrace::new();
    trace.record("enroll_read");
    let start = tokio::time::Instant::now();
    let result = trace
        .wait(
            "private-host-sentinel",
            crate::dial::DIAL_TIMEOUT,
            &AtomicBool::new(true),
            std::future::pending(),
        )
        .await;
    assert_eq!(
        tokio::time::Instant::now() - start,
        crate::dial::DIAL_TIMEOUT + REPLY_WAIT
    );
    assert!(result.unwrap_err().contains("did not answer"));
    trace.finish(false);
    assert_eq!(
        recorded.phases(),
        [
            "attempt_started",
            "enroll_read",
            "enroll_deadline",
            "enroll_failed",
        ]
    );
    assert!(!recorded.leaks_private());
}

/// A server never reached (no request sent) fails at the dial budget: an
/// absent computer is named as quickly as before.
#[tokio::test(start_paused = true)]
async fn an_unsent_request_fails_at_the_dial_budget() {
    let trace = EnrollmentTrace::new();
    let start = tokio::time::Instant::now();
    let result = trace
        .wait(
            "host",
            crate::dial::DIAL_TIMEOUT,
            &AtomicBool::new(false),
            std::future::pending(),
        )
        .await;
    assert_eq!(
        tokio::time::Instant::now() - start,
        crate::dial::DIAL_TIMEOUT
    );
    assert!(result.unwrap_err().contains("within 15s"));
}

/// The CI failure: the request went out, and the server took longer than
/// the dial budget to issue (13 s of work on a loaded host). Its reply
/// still lands instead of a consumed ticket and "is the computer awake?".
#[tokio::test(start_paused = true)]
async fn a_slow_issue_after_the_request_went_out_still_enrolls() {
    let trace = EnrollmentTrace::new();
    let sent = AtomicBool::new(false);
    let exchanged = async {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        sent.store(true, std::sync::atomic::Ordering::Relaxed);
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        Ok("chain".to_owned())
    };
    let result = trace
        .wait("host", crate::dial::DIAL_TIMEOUT, &sent, exchanged)
        .await;
    assert_eq!(result.unwrap(), "chain");
}

#[tokio::test]
async fn typed_exchange_errors_remain_distinct_before_redaction() {
    let cases = [
        (
            DialError::Unreachable("private-endpoint-sentinel".into()),
            "enroll_unreachable",
        ),
        (
            DialError::Stalled("private-error-sentinel".into()),
            "enroll_stalled",
        ),
        (
            DialError::AuthRefused("private-token-sentinel".into()),
            "enroll_refused",
        ),
        (
            DialError::Connect("private-chain-sentinel".into()),
            "enroll_exchange_failed",
        ),
        (
            DialError::Io(std::io::Error::other("private-io-sentinel")),
            "enroll_exchange_failed",
        ),
        (
            DialError::AuthorityChanged(phux_dial::AuthorityChange {
                pinned: "private-pin-sentinel".into(),
                presented: None,
            }),
            "enroll_authority_changed",
        ),
    ];
    for (error, phase) in cases {
        let recorded = Recorded::default();
        let _guard = tracing::subscriber::set_default(recorded.clone());
        let trace = EnrollmentTrace::new();
        assert!(
            trace
                .wait(
                    "private-host-sentinel",
                    crate::dial::DIAL_TIMEOUT,
                    &AtomicBool::new(false),
                    std::future::ready(Err(error)),
                )
                .await
                .is_err()
        );
        trace.finish(false);
        assert_eq!(
            recorded.phases(),
            ["attempt_started", phase, "enroll_failed"]
        );
        assert!(!recorded.leaks_private());
    }
}
