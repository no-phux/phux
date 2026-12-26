//! Observe actual admission/enrollment, not a manually constructed phase list.
use super::*;
use std::sync::Mutex;
use tracing::instrument::WithSubscriber as _;

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Capture {
    fn dispatch(&self) -> tracing::Dispatch {
        let writer = self.clone();
        crate::test_support::scoped_dispatch(
            tracing_subscriber::fmt()
                .with_env_filter("off,phux_server::enrollment_diagnostics=debug")
                .json()
                .without_time()
                .with_ansi(false)
                .with_writer(move || writer.clone())
                .finish(),
        )
    }

    fn rows(&self) -> Vec<serde_json::Value> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

fn endpoint(paired: &Paired) -> quinn::Endpoint {
    let tls =
        phux_dial::tls::client_config(&paired.trust(), Some(phux_protocol::policy::ENROLL_ALPN))
            .unwrap();
    let config = quinn::ClientConfig::new(Arc::new(
        quinn::crypto::rustls::QuicClientConfig::try_from(tls).unwrap(),
    ));
    let mut endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    endpoint.set_default_client_config(config);
    endpoint
}

fn assert_order(rows: &[serde_json::Value], expected: &[&str]) {
    let identity = rows[0]["fields"]["enrollment"].as_u64().unwrap();
    assert!(identity > 0);
    let mut remaining = rows;
    for phase in expected {
        let position = remaining
            .iter()
            .position(|row| row["fields"]["phase"] == *phase)
            .unwrap_or_else(|| panic!("missing {phase}: {rows:?}"));
        assert_eq!(remaining[position]["fields"]["enrollment"], identity);
        remaining = &remaining[position + 1..];
    }
}

#[tokio::test]
async fn actual_enrollment_correlates_handshake_request_work_and_reply() {
    let paired = Paired::new();
    let (listener, addr) = paired.listener(true);
    let key = rcgen::KeyPair::generate().unwrap();
    let ticket = paired.ticket();
    let capture = Capture::default();
    let chain = enroll_on(
        &listener,
        addr,
        paired.trust(),
        Request {
            ticket: ticket.clone(),
            csr: csr(&key),
        },
    )
    .with_subscriber(capture.dispatch())
    .await
    .unwrap();
    check_issued_chain(
        &chain,
        &rcgen::PublicKeyData::subject_public_key_info(&key),
        Some(&crate::workload::ca_fingerprint(&paired.paths.ca_cert).unwrap()),
    )
    .unwrap();
    assert_order(
        &capture.rows(),
        &[
            "Incoming",
            "HandshakeStarted",
            "HandshakeComplete",
            "StreamWaiting",
            "StreamAccepted",
            "RequestReading",
            "RequestReceived",
            "WorkQueued",
            "WorkJoined",
            "DeliveryStarted",
            "WriteComplete",
            "FinQueued",
            "DeliveryAcknowledged",
        ],
    );

    // A replay is still refused, not retried or issued another credential.
    let refused = Capture::default();
    let result = enroll_on(
        &listener,
        addr,
        paired.trust(),
        Request {
            ticket,
            csr: csr(&rcgen::KeyPair::generate().unwrap()),
        },
    )
    .with_subscriber(refused.dispatch())
    .await;
    assert!(matches!(result, Err(DialError::AuthRefused(_))));
    assert_order(
        &refused.rows(),
        &[
            "Incoming",
            "HandshakeStarted",
            "HandshakeComplete",
            "RequestReceived",
            "WorkQueued",
            "WorkJoined",
            "DeliveryStarted",
            "WriteComplete",
            "FinQueued",
            "DeliveryAcknowledged",
        ],
    );
    assert_eq!(
        crate::workload::WorkloadRegistry::load(&paired.paths.registry)
            .unwrap()
            .credentials()
            .len(),
        1
    );
}

#[tokio::test]
async fn incoming_is_recorded_before_the_admission_future_is_polled() {
    let paired = Paired::new();
    let (listener, addr) = paired.listener(true);
    let client = endpoint(&paired);
    let _connecting = client.connect(addr, "localhost").unwrap();
    let incoming = tokio::time::timeout(Duration::from_secs(2), listener.endpoint.accept())
        .await
        .unwrap()
        .unwrap();
    let capture = Capture::default();
    let pending = tracing::dispatcher::with_default(&capture.dispatch(), || {
        super::super::admission::PendingHandshake::new(incoming)
    });
    let rows = capture.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["fields"]["phase"], "Incoming");
    // No admission or handshake future has been polled.
    drop(pending);
}

#[tokio::test]
async fn a_connected_enrollment_peer_without_a_stream_keeps_the_admission_deadline() {
    let paired = Paired::new();
    let (listener, addr) = paired.listener(true);
    let client = endpoint(&paired);
    let capture = Capture::default();
    let closed = tokio::time::timeout(Duration::from_secs(15), async {
        let peer = async {
            let conn = client.connect(addr, "localhost").unwrap().await.unwrap();
            conn.closed().await
        };
        tokio::select! {
            closed = peer => closed,
            _ = listener.accept() => panic!("a silent enrollment is never a consumer"),
            () = async {
                while capture.rows().last().is_none_or(|row| row["fields"]["phase"] != "StreamWaiting") {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                crate::test_support::skip(super::super::ADMISSION_DEADLINE).await;
                std::future::pending::<()>().await;
            } => unreachable!(),
        }
    })
    .with_subscriber(capture.dispatch())
    .await
    .expect("the existing request admission deadline still closes the peer");
    let quinn::ConnectionError::ApplicationClosed(close) = closed else {
        panic!("expected existing enrollment refusal, got {closed:?}");
    };
    assert_eq!(
        close.error_code,
        quinn::VarInt::from_u32(super::super::AUTH_FAILED_CODE)
    );
    let rows = capture.rows();
    assert_order(
        &rows,
        &[
            "Incoming",
            "HandshakeStarted",
            "HandshakeComplete",
            "StreamWaiting",
            "RequestDeadline",
        ],
    );
    assert!(
        rows.iter()
            .all(|row| row["fields"]["phase"] != "StreamAccepted")
    );
    let end = rows.last().unwrap();
    assert!(
        end["fields"]["elapsed_ms"].as_u64().unwrap()
            >= u64::try_from(super::super::ADMISSION_DEADLINE.as_millis()).unwrap()
    );
}
