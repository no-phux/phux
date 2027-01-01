//! Fixed, payload-free enrollment boundaries for isolated native qualification.
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::time::Instant;

static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Phase {
    Incoming,
    HandshakeStarted,
    HandshakeComplete,
    HandshakeFailed,
    HandshakeDeadline,
    StreamWaiting,
    StreamAccepted,
    RequestReading,
    RequestReceived,
    RequestFailed,
    RequestDeadline,
    WorkQueued,
    WorkStarted,
    Issued,
    Refused,
    WorkJoined,
    TaskFailed,
    DeliveryStarted,
    WriteComplete,
    FinQueued,
    DeliveryAcknowledged,
    DeliveryPeerStopped,
    DeliveryFailed,
    DeliveryDeadline,
}

#[derive(Clone, Copy)]
pub(in super::super) struct Trace {
    enrollment: u64,
    started: Instant,
}

impl Trace {
    pub(in super::super) fn new() -> Self {
        Self {
            enrollment: NEXT.fetch_add(1, Ordering::Relaxed),
            started: Instant::now(),
        }
    }

    pub(in super::super) fn record(self, phase: Phase) {
        // A field-free root prevents inherited remote/credential fields from
        // entering these events, including in tracing's JSON formatter.
        let span = diagnostic_span();
        let _entered = span.enter();
        tracing::debug!(
            target: "phux_server::enrollment_diagnostics", parent: &span,
            enrollment = self.enrollment,
            elapsed_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            ?phase
        );
    }

    pub(in super::super) fn snapshot(self, phase: Phase, conn: &quinn::Connection) {
        if tracing::enabled!(
            target: "phux_server::enrollment_diagnostics", tracing::Level::DEBUG
        ) {
            // stats() releases Quinn's lock before any synchronous tracing I/O.
            self.record_stats(phase, &conn.stats());
        }
    }

    fn record_stats(self, phase: Phase, stats: &quinn::ConnectionStats) {
        let span = diagnostic_span();
        let _entered = span.enter();
        tracing::debug!(
            target: "phux_server::enrollment_diagnostics", parent: &span,
            enrollment = self.enrollment,
            elapsed_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            ?phase,
            udp_tx = stats.udp_tx.datagrams,
            udp_rx = stats.udp_rx.datagrams,
            stream_tx = stats.frame_tx.stream,
            ack_rx = stats.frame_rx.acks,
            lost_packets = stats.path.lost_packets,
            congestion_events = stats.path.congestion_events,
            cwnd = stats.path.cwnd,
            rtt_us = u64::try_from(stats.path.rtt.as_micros()).unwrap_or(u64::MAX),
        );
    }
}

fn diagnostic_span() -> tracing::Span {
    tracing::debug_span!(
        target: "phux_server::enrollment_diagnostics", parent: None, "enrollment_diagnostic"
    )
}

pub(super) const fn delivery_phase(
    result: &Result<Result<Option<quinn::VarInt>, ()>, tokio::time::error::Elapsed>,
) -> Phase {
    match result {
        Err(_) => Phase::DeliveryDeadline,
        Ok(Err(())) => Phase::DeliveryFailed,
        Ok(Ok(Some(_))) => Phase::DeliveryPeerStopped,
        Ok(Ok(None)) => Phase::DeliveryAcknowledged,
    }
}

#[cfg(test)]
mod tests;
