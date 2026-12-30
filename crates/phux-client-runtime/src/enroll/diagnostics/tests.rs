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
            &AtomicBool::new(true),
            std::future::pending(),
        )
        .await;
    assert_eq!(
        tokio::time::Instant::now() - start,
        crate::dial::DIAL_TIMEOUT + REPLY_WAIT
    );
    let error = result.unwrap_err();
    assert!(error.contains("did not answer") && error.contains(CODE_MAY_BE_USED));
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
            &AtomicBool::new(false),
            std::future::pending(),
        )
        .await;
    assert_eq!(
        tokio::time::Instant::now() - start,
        crate::dial::DIAL_TIMEOUT
    );
    let error = result.unwrap_err();
    assert!(error.contains("within 15s") && !error.contains(CODE_MAY_BE_USED));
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
        .wait("host", crate::dial::DIAL_TIMEOUT, &sent, &sent, exchanged)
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

/// Enroll with a server that hangs up with `code` after the handshake, or
/// only once it has the whole request, as one that issued and then lost its
/// reply does.
async fn hung_up(reads: bool, code: u32) -> Result<String, Box<dyn std::error::Error>> {
    let made = rcgen::generate_simple_self_signed(["localhost".to_owned()])?;
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
    let provider = Arc::new(phux_dial::tls::provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key)?;
    tls.alpn_protocols = vec![phux_protocol::policy::ENROLL_ALPN.to_vec()];
    let tls = quinn::crypto::rustls::QuicServerConfig::try_from(tls)?;
    let endpoint = quinn::Endpoint::server(
        quinn::ServerConfig::with_crypto(Arc::new(tls)),
        "127.0.0.1:0".parse()?,
    )?;
    let dial = EnrollDial {
        addr: endpoint.local_addr()?,
        alternates: Vec::new(),
        server_name: "localhost".to_owned(),
        trust: phux_dial::CertTrust::SkipVerify,
        inner: None,
    };
    let request = Request {
        ticket: vec![0xab; 32],
        csr: vec![1, 2, 3],
    };
    let server = async {
        let connection = endpoint.accept().await.ok_or("no connection")?.await?;
        if reads {
            let (_send, mut recv) = connection.accept_bi().await?;
            recv.read_to_end(phux_protocol::enroll::MAX_REQUEST).await?;
        }
        connection.close(code.into(), b"");
        endpoint.wait_idle().await;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let trace = EnrollmentTrace::new();
    let (result, hang_up) = tokio::join!(trace.exchange("host", &dial, &request), server);
    hang_up?;
    Ok(result.unwrap_err())
}

/// A reply lost after the request arrived says that the code may be used.
/// A refusal is an answer and keeps its own words.
#[tokio::test]
async fn a_reply_lost_after_the_request_never_reads_as_an_unspent_code()
-> Result<(), Box<dyn std::error::Error>> {
    let lost = hung_up(true, 0).await?;
    assert!(lost.contains(CODE_MAY_BE_USED), "{lost}");
    let refused = hung_up(true, phux_dial::quic::AUTH_FAILED_CODE).await?;
    assert!(refused.contains("refused this device's credential"));
    assert!(!refused.contains(CODE_MAY_BE_USED), "{refused}");
    Ok(())
}

/// Every error once the request is exposed carries the phrase, also those
/// worded as an unreachable server.
#[tokio::test]
async fn an_unreachable_error_after_the_request_says_the_code_may_be_used() {
    for (exposed, error) in [
        (true, DialError::Unreachable("timed out".into())),
        (true, DialError::Stalled("idle".into())),
        (false, DialError::Unreachable("timed out".into())),
        (false, DialError::Stalled("idle".into())),
    ] {
        let flag = AtomicBool::new(exposed);
        let failed = std::future::ready(Err(error));
        let result = EnrollmentTrace::new()
            .wait("host", crate::dial::DIAL_TIMEOUT, &flag, &flag, failed)
            .await;
        assert_eq!(result.unwrap_err().contains(CODE_MAY_BE_USED), exposed);
    }
}
