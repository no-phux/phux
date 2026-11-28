//! The enrollment ALPN on a QUIC listener (`docs/remote.md#pairing-with-a-link`,
//! ADR-0154): one request, one reply, then the connection closes. Nothing
//! here reads a phux frame or mints a grant.

use phux_protocol::enroll::{MAX_REQUEST, Reply, Request};
use tracing::{debug, info};

use super::{ADMISSION_DEADLINE, AUTH_FAILED_CODE};
use crate::workload::WorkloadPaths;

mod diagnostics;
pub(super) use diagnostics::{Phase, Trace};

/// How long the reply may take to reach the device before the connection
/// closes anyway.
const REPLY_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// Serve one enrollment exchange on `conn`, then close it.
pub(super) async fn serve(conn: &quinn::Connection, paths: &WorkloadPaths, trace: Trace) {
    let Some((mut send, bytes)) = request(conn, trace).await else {
        conn.close(AUTH_FAILED_CODE.into(), b"unauthorized");
        return;
    };
    trace.record(Phase::RequestReceived);
    let reply = match Request::decode(&bytes) {
        Ok(request) => issue(paths.clone(), request, trace).await,
        Err(error) => {
            debug!(remote = %conn.remote_address(), %error, "enrollment request malformed");
            Reply::Refused
        }
    };
    let refused = matches!(reply, Reply::Refused);
    deliver(conn, &mut send, &reply, trace).await;
    if refused {
        conn.close(AUTH_FAILED_CODE.into(), b"unauthorized");
    } else {
        conn.close(0_u32.into(), b"enrolled");
    }
}

async fn request(conn: &quinn::Connection, trace: Trace) -> Option<(quinn::SendStream, Vec<u8>)> {
    let exchange = async {
        trace.record(Phase::StreamWaiting);
        let (send, mut recv) = conn.accept_bi().await.ok()?;
        trace.record(Phase::StreamAccepted);
        trace.record(Phase::RequestReading);
        let bytes = recv.read_to_end(MAX_REQUEST).await.ok()?;
        Some((send, bytes))
    };
    let received = tokio::time::timeout(ADMISSION_DEADLINE, exchange).await;
    let Ok(Some(pair)) = received else {
        let phase = if received.is_err() {
            Phase::RequestDeadline
        } else {
            Phase::RequestFailed
        };
        trace.snapshot(phase, conn);
        debug!(remote = %conn.remote_address(), "enrollment request missing, oversized, or late");
        return None;
    };
    Some(pair)
}

async fn deliver(
    conn: &quinn::Connection,
    send: &mut quinn::SendStream,
    reply: &Reply,
    trace: Trace,
) {
    let delivered = async {
        trace.snapshot(Phase::DeliveryStarted, conn);
        send.write_all(&reply.encode()).await.map_err(|_| ())?;
        trace.snapshot(Phase::WriteComplete, conn);
        send.finish().map_err(|_| ())?;
        trace.record(Phase::FinQueued);
        send.stopped().await.map_err(|_| ())
    };
    trace.snapshot(
        diagnostics::delivery_phase(&tokio::time::timeout(REPLY_DEADLINE, delivered).await),
        conn,
    );
}

/// Redeem, sign, and record off the runtime thread: file locks, fsyncs, and
/// signing all block.
async fn issue(paths: WorkloadPaths, request: Request, trace: Trace) -> Reply {
    trace.record(Phase::WorkQueued);
    let joined = tokio::task::spawn_blocking(move || {
        trace.record(Phase::WorkStarted);
        let result =
            crate::workload::tickets::enroll_with_ticket(&paths, &request.ticket, &request.csr);
        trace.record(if result.is_ok() {
            Phase::Issued
        } else {
            Phase::Refused
        });
        result
    })
    .await;
    trace.record(if joined.is_ok() {
        Phase::WorkJoined
    } else {
        Phase::TaskFailed
    });
    match joined {
        Ok(Ok(enrolled)) => {
            info!(
                ticket = %enrolled.ticket,
                credential = %enrolled.credential,
                "workload credential enrolled with a ticket; `phux workload revoke` it if this was not your device"
            );
            Reply::Issued(enrolled.chain_pem)
        }
        Ok(Err(error)) => {
            info!(%error, "enrollment refused");
            Reply::Refused
        }
        Err(error) => {
            debug!(%error, "enrollment task failed");
            Reply::Refused
        }
    }
}
