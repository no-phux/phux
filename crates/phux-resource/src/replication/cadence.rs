//! State-sync tick cadence and the RTT estimate.

/// State-sync tick interval (~33 Hz) while no consumer is registered.
pub const DEFAULT_TICK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(30);

/// State-sync tick interval (50 Hz) while any consumer is registered.
///
/// Each consumer's in-flight window paces sending, so a slow round trip
/// delays each screen but need not thin them: RTT/2 held a 300 ms link to
/// about 8 screens a second.
pub const MIN_TICK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(20);

/// RTT EMA factor, `srtt = (1 - α)·srtt + α·sample` (RFC 6298's 1/8), so one
/// spike nudges rather than yanks the cadence.
pub const RTT_EMA_ALPHA: f64 = 0.125;

/// Smallest cadence change that rebuilds the shared timer.
pub const TICK_RESET_DEADBAND: std::time::Duration = std::time::Duration::from_millis(5);

/// Per-consumer smoothed RTT (Mosh §3), one sample per `FRAME_ACK`. `None`
/// until the first sample.
#[derive(Debug, Clone, Copy, Default)]
pub struct RttEstimator {
    /// Smoothed RTT (`srtt`). `None` until the first sample lands.
    srtt: Option<std::time::Duration>,
}

impl RttEstimator {
    /// Fold one sample in: the first seeds `srtt`, later ones blend by
    /// [`RTT_EMA_ALPHA`].
    pub fn observe(&mut self, sample: std::time::Duration) {
        let sample_s = sample.as_secs_f64();
        let next = self.srtt.map_or(sample_s, |prev| {
            let prev_s = prev.as_secs_f64();
            RTT_EMA_ALPHA.mul_add(sample_s, (1.0 - RTT_EMA_ALPHA) * prev_s)
        });
        // `from_secs_f64` panics on bad input; clamp first.
        self.srtt = Some(std::time::Duration::from_secs_f64(next.clamp(0.0, 3600.0)));
    }

    /// The current smoothed RTT, or `None` if no sample has landed yet.
    #[must_use]
    pub const fn smoothed(&self) -> Option<std::time::Duration> {
        self.srtt
    }
}
