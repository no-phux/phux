//! Per-consumer replicated-state delivery, independent of resource kind.
//!
//! A kind supplies its reference type `R` (what one consumer's mirror holds)
//! and a delta builder that diffs live state against an `R`. The builder,
//! the mailbox, and frame construction stay with the kind; [`ConsumerSync`]
//! owns the rest of one consumer's delivery state:
//!
//! - output `seq` allocation from the bootstrap cut;
//! - `FRAME_ACK` admission: matching generation, strictly newer than the
//!   last ack, below the next `seq`. A rejected ack changes nothing;
//! - an RTT and delivery-rate sample from the newest emit an ack covers,
//!   which size the in-flight window ([`ConsumerSync::may_send`]);
//! - the `needs_initial_emit` and `behind` walk flags.
//!
//! Emit instants are capped at [`MAX_EMIT_INSTANTS`], so a consumer that
//! never acks cannot grow them.

mod cadence;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use phux_protocol::ids::{BootstrapId, StreamId};
use tokio::time::Instant;

pub use cadence::{
    DEFAULT_TICK_INTERVAL, MIN_TICK_INTERVAL, RTT_EMA_ALPHA, RttEstimator, TICK_RESET_DEADBAND,
};

/// Cap on [`ConsumerSync::emit_instants`], for a consumer that never acks: about 5 s of ticks at the 20 ms floor.
pub const MAX_EMIT_INSTANTS: usize = 256;

/// Smallest in-flight window, in body bytes.
///
/// It is what a consumer may have unacked before any rate sample, and the
/// floor after. 8 KiB stalled a flood's first round trip (a 563 ms freeze at
/// 600 ms RTT on the Linux rig); 64 KiB did not, and cost nothing on a
/// 100 KB/s link.
pub const MIN_WINDOW_BYTES: u64 = 64 * 1024;

/// Window gain over the measured bandwidth-delay product, so the delivery
/// rate can grow past what was last sent (BBR's `cwnd_gain`).
pub const WINDOW_GAIN: u64 = 2;

/// Per-ack decay of the delivery-rate maximum, as a divisor: each ack
/// lowers it by 1/50, so a link that slows is noticed within a few dozen
/// acks.
pub const RATE_DECAY: u64 = 50;

/// One shipped `seq` still awaiting its ack.
#[derive(Debug, Clone, Copy)]
pub struct Emit {
    /// When it shipped.
    pub at: Instant,
    /// Its body length.
    pub bytes: u64,
    /// [`ConsumerSync::delivered`] when it shipped.
    pub delivered: u64,
}

/// Why [`ConsumerSync::ack`] refused a `FRAME_ACK`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AckRejection {
    /// At or below the last ack: cumulative, so nothing new.
    Stale {
        /// The highest seq already acked.
        last_acked_seq: u64,
    },
    /// At or beyond the next seq: never emitted.
    BeyondEmitted {
        /// The seq the next emit will carry.
        next_seq: u64,
    },
}

/// One consumer's replicated-state delivery state, generic over the kind's
/// reference type `R`.
pub struct ConsumerSync<R> {
    /// Emit-once reference: the delta builder diffs against it and advances
    /// it on emit.
    pub reference: R,
    /// Logical protocol-0.7 subscription identity.
    pub stream_id: StreamId,
    /// Replica generation currently receiving live output.
    pub bootstrap_id: BootstrapId,
    /// Per-consumer `RESOURCE_OUTPUT` sequence, starting at 1.
    pub next_seq: u64,
    /// Highest acked `seq`; `0` before any ack.
    pub last_acked_seq: u64,
    /// Set at registration: walk once on the next tick even if the resource
    /// is clean.
    pub needs_initial_emit: bool,
    /// A tick skipped this consumer on a full mailbox, so its reference is
    /// behind live state; keeps the walk going on a clean resource until it
    /// is served.
    pub behind: bool,
    /// Smoothed RTT for the adaptive cadence.
    pub rtt: RttEstimator,
    /// In-flight `seq`s, for RTT, delivery rate and the window. Pruned on ack
    /// and capped at [`MAX_EMIT_INSTANTS`].
    pub emit_instants: BTreeMap<u64, Emit>,
    /// Body bytes acked so far.
    pub delivered: u64,
    /// Lowest RTT sample seen: the path's delay without queueing.
    // ponytail: never expires, so a path that gets slower keeps a small
    // window; refresh it over a time window if consumers roam.
    pub min_rtt: Option<std::time::Duration>,
    /// Decaying maximum of the delivery-rate samples, bytes per second.
    pub delivery_rate: u64,
}

impl<R> std::fmt::Debug for ConsumerSync<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConsumerSync")
            .field("next_seq", &self.next_seq)
            .field("last_acked_seq", &self.last_acked_seq)
            .finish_non_exhaustive()
    }
}

impl<R> ConsumerSync<R> {
    /// A freshly registered emit-once consumer whose first emit carries
    /// `next_seq` (the bootstrap cut). It is walked on the next tick.
    #[must_use]
    pub fn new(
        stream_id: StreamId,
        bootstrap_id: BootstrapId,
        next_seq: u64,
        reference: R,
    ) -> Self {
        Self {
            reference,
            stream_id,
            bootstrap_id,
            next_seq,
            last_acked_seq: 0,
            needs_initial_emit: true,
            behind: false,
            // Cold-start cadence until the first ack round-trip.
            rtt: RttEstimator::default(),
            emit_instants: BTreeMap::new(),
            delivered: 0,
            min_rtt: None,
            delivery_rate: 0,
        }
    }

    /// Whether an ack names this consumer's current stream generation.
    #[must_use]
    pub fn matches_generation(&self, stream_id: StreamId, bootstrap_id: BootstrapId) -> bool {
        self.stream_id == stream_id && self.bootstrap_id == bootstrap_id
    }

    /// Read-only admission of a cumulative ack for `seq`.
    ///
    /// # Errors
    ///
    /// [`AckRejection`] when `seq` is not newer than the last ack or was
    /// never emitted.
    pub const fn admit_ack(&self, seq: u64) -> Result<(), AckRejection> {
        if seq <= self.last_acked_seq {
            return Err(AckRejection::Stale {
                last_acked_seq: self.last_acked_seq,
            });
        }
        if seq >= self.next_seq {
            return Err(AckRejection::BeyondEmitted {
                next_seq: self.next_seq,
            });
        }
        Ok(())
    }

    /// Apply a cumulative ack for `seq`: advance `last_acked_seq` and the RTT
    /// estimate. Returns the RTT sample folded in, if an emit instant covered
    /// `seq`.
    ///
    /// # Errors
    ///
    /// [`AckRejection`] from [`Self::admit_ack`]; nothing changes.
    pub fn ack(&mut self, seq: u64) -> Result<Option<std::time::Duration>, AckRejection> {
        self.admit_ack(seq)?;
        self.last_acked_seq = seq;
        Ok(self.fold_rtt_sample(seq))
    }

    /// Turn the ack into RTT and delivery-rate samples from the newest
    /// covered emit, then prune every covered emit.
    fn fold_rtt_sample(&mut self, seq: u64) -> Option<std::time::Duration> {
        let newest = self
            .emit_instants
            .range(..=seq)
            .next_back()
            .map(|(_, &e)| e);
        while let Some(entry) = self.emit_instants.first_entry()
            && *entry.key() <= seq
        {
            self.delivered += entry.remove().bytes;
        }
        let newest = newest?;
        let sample = Instant::now().saturating_duration_since(newest.at);
        self.rtt.observe(sample);
        self.min_rtt = Some(self.min_rtt.map_or(sample, |min| min.min(sample)));
        // Bytes acked while `newest` was in flight, over its round trip.
        let micros = u64::try_from(sample.as_micros()).unwrap_or(u64::MAX).max(1);
        let rate = (self.delivered - newest.delivered).saturating_mul(1_000_000) / micros;
        self.delivery_rate = rate.max(self.delivery_rate - self.delivery_rate / RATE_DECAY);
        Some(sample)
    }

    /// Body bytes shipped and not yet acked.
    #[must_use]
    pub fn in_flight(&self) -> u64 {
        self.emit_instants.values().map(|e| e.bytes).sum()
    }

    /// Whether another delta may ship: nothing is in flight, or less than
    /// [`WINDOW_GAIN`] bandwidth-delay products, floored at
    /// [`MIN_WINDOW_BYTES`]. Keeps stale deltas out of the send buffer; a
    /// held delta costs nothing, since the next one diffs against the last
    /// one sent.
    #[must_use]
    pub fn may_send(&self) -> bool {
        let bdp = self.min_rtt.map_or(0, |rtt| {
            let micros = u64::try_from(rtt.as_micros()).unwrap_or(u64::MAX);
            self.delivery_rate.saturating_mul(micros) / 1_000_000
        });
        let window = WINDOW_GAIN.saturating_mul(bdp).max(MIN_WINDOW_BYTES);
        let in_flight = self.in_flight();
        in_flight == 0 || in_flight < window
    }

    /// Start this consumer's tick turn: clear `needs_initial_emit`.
    pub const fn begin_turn(&mut self) {
        self.needs_initial_emit = false;
    }

    /// The mailbox was full: the reference is held and the walk continues
    /// on a clean resource until this consumer is served.
    pub const fn mark_behind(&mut self) {
        self.behind = true;
    }

    /// The mailbox had room: this consumer is served this tick.
    pub const fn mark_served(&mut self) {
        self.behind = false;
    }

    /// Whether this consumer must be walked on a clean resource: never
    /// served, or owed a backpressured delta.
    #[must_use]
    pub const fn must_walk_when_clean(&self) -> bool {
        self.needs_initial_emit || self.behind
    }

    /// Take the `seq` for the frame about to ship.
    pub const fn allocate_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        seq
    }

    /// Record a shipped `seq` of `bytes` for RTT, rate and the window,
    /// bounded by [`MAX_EMIT_INSTANTS`].
    pub fn record_emit(&mut self, seq: u64, bytes: usize) {
        let emit = Emit {
            at: Instant::now(),
            bytes: bytes as u64,
            delivered: self.delivered,
        };
        self.emit_instants.insert(seq, emit);
        while self.emit_instants.len() > MAX_EMIT_INSTANTS {
            self.emit_instants.pop_first();
        }
    }
}
