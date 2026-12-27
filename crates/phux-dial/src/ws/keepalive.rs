//! When a quiet WebSocket is asked, and when its peer counts as gone.

use std::time::Duration;

use tokio::time::Instant;

/// How often an otherwise silent WebSocket sends a client-initiated ping.
/// Every RFC 6455 peer answers with a pong, so this needs no server support.
const WS_PING_INTERVAL: Duration = Duration::from_secs(10);

/// How long a WebSocket may go without *any* inbound message before the peer
/// is declared gone: three pings, so losing one is tolerated. A ping that went
/// out late still gets [`WS_PING_INTERVAL`] for its answer.
pub const WS_LIVENESS_TIMEOUT: Duration = WS_PING_INTERVAL.saturating_mul(3);

/// What the keepalive wants done next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsLiveness {
    /// Nothing is due; wait at most this long before asking again.
    Idle(Duration),
    /// Send a ping now.
    Ping,
    /// Nothing has arrived within the liveness timeout, and nothing answered
    /// the last ping: the peer is gone.
    Dead,
}

/// Ping/pong liveness policy for one WebSocket, as a clock-injected pure
/// state machine.
///
/// **Any** inbound message counts as proof of life, so a busy session never
/// pings.
#[derive(Debug, Clone, Copy)]
pub struct WsKeepalive {
    pub(super) ping_interval: Duration,
    pub(super) liveness_timeout: Duration,
    last_inbound: Instant,
    /// When the last ping went out; reset by inbound traffic.
    last_ping: Option<Instant>,
}

impl WsKeepalive {
    /// The production policy: 10s pings, [`WS_LIVENESS_TIMEOUT`].
    #[must_use]
    pub const fn new(now: Instant) -> Self {
        Self::with_timings(now, WS_PING_INTERVAL, WS_LIVENESS_TIMEOUT)
    }

    pub(super) const fn with_timings(
        now: Instant,
        ping_interval: Duration,
        liveness_timeout: Duration,
    ) -> Self {
        Self {
            ping_interval,
            liveness_timeout,
            last_inbound: now,
            last_ping: None,
        }
    }

    /// Record that something arrived from the peer.
    pub const fn note_inbound(&mut self, now: Instant) {
        self.last_inbound = now;
        self.last_ping = None;
    }

    /// Record that a ping was handed to the sink.
    pub const fn note_ping(&mut self, now: Instant) {
        self.last_ping = Some(now);
    }

    /// What to do at `now`.
    ///
    /// A process that got no turn for longer than the timeout may not have
    /// asked at all: it asks before it calls the peer gone.
    #[must_use]
    pub fn poll(&self, now: Instant) -> WsLiveness {
        let next_at = self.last_ping.unwrap_or(self.last_inbound) + self.ping_interval;
        if now < next_at {
            return WsLiveness::Idle(next_at - now);
        }
        let is_over = now >= self.last_inbound + self.liveness_timeout;
        if is_over && self.last_ping.is_some() {
            return WsLiveness::Dead;
        }
        WsLiveness::Ping
    }
}
