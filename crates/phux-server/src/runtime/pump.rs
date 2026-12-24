//! Shared per-generation state for the pane output pumps (the ATTACH pump in
//! [`crate::runtime::apps::terminal::attach`] and the `ATTACH_RESOURCE` pump in
//! [`crate::runtime::commands`]).
//!
//! [`PumpGeneration`] keeps its flags private so no pump can put a live delta
//! on the wire without asking [`PumpGeneration::forwards`].

use std::pin::Pin;
use std::time::Duration;

use phux_protocol::ids::BootstrapId;
use phux_protocol::wire::frame::FrameKind;
use tokio::sync::mpsc::error::TrySendError;

use crate::resource::{ResourceOutput, ResyncAudience, ResyncTarget};
use crate::state::Outbound;

/// The first bootstrap generation of a stream, for every kind.
pub(super) const fn initial_bootstrap_id() -> BootstrapId {
    match BootstrapId::new(1) {
        Some(id) => id,
        None => unreachable!(),
    }
}

/// Outcome of offering one live frame to a consumer mailbox without parking.
pub(super) enum MailboxForward {
    /// The frame is on the mailbox.
    Sent,
    /// The consumer went away.
    Closed,
    /// The mailbox is full: parking would keep the pump off the broadcast
    /// and could lose a fenced resync.
    Full,
}

/// Offer `frame` to `out_tx`. A full mailbox with a `room_until` gives a wait
/// for capacity until then. Every chunk of output comes through here, so the
/// wait is made only when it is needed, and on the heap.
pub(super) fn send_frame(
    out_tx: &tokio::sync::mpsc::Sender<Outbound>,
    frame: FrameKind,
    room_until: impl FnOnce() -> Option<std::time::Instant>,
) -> Result<MailboxForward, Pin<Box<impl Future<Output = MailboxForward>>>> {
    match out_tx.try_send(Outbound::Frame(frame)) {
        Ok(()) => Ok(MailboxForward::Sent),
        Err(TrySendError::Closed(_)) => Ok(MailboxForward::Closed),
        Err(TrySendError::Full(frame)) => match room_until() {
            Some(until) => Err(Box::pin(send_until(out_tx, frame, until))),
            None => Ok(MailboxForward::Full),
        },
    }
}

async fn send_until(
    out_tx: &tokio::sync::mpsc::Sender<Outbound>,
    frame: Outbound,
    until: std::time::Instant,
) -> MailboxForward {
    match tokio::time::timeout_at(until.into(), out_tx.send(frame)).await {
        Ok(Ok(())) => MailboxForward::Sent,
        Ok(Err(_)) => MailboxForward::Closed,
        Err(_) => MailboxForward::Full,
    }
}

/// Stop all output tasks for a subscription, including tasks blocked inside
/// bootstrap publication or a send to a full consumer mailbox.
pub(super) async fn stop_output(
    state: &crate::state::SharedState,
    client: crate::state::ClientId,
    terminal: phux_core::ResourceId,
) {
    let completions = state.with_mut(|s| {
        s.resources_mut().cancel_pump(client, terminal);
        s.resources_mut().stop_output_pumps(client, terminal)
    });
    for done in completions {
        done.cancelled().await;
    }
}

/// First wait for a replacement generation before asking again: well above
/// the actor's resync debounce, so a coalescing resync never looks lost.
const GAP_RESYNC_RETRY: Duration = Duration::from_millis(500);
const _: () = assert!(
    GAP_RESYNC_RETRY.as_millis() >= crate::resource::RESIZE_RESYNC_DEBOUNCE.as_millis() * 4
);

/// Ceiling on the doubling retry backoff, which keeps many fenced pumps on
/// one pane from hammering the actor's debounce in lockstep.
const GAP_RESYNC_MAX_BACKOFF: Duration = Duration::from_secs(4);

/// Resync requests one gap gets before it is unrecoverable (~11.5s): an actor
/// that never answers ends in a terminal `ERROR`, not a frozen screen.
const GAP_RESYNC_MAX_ATTEMPTS: u32 = 5;

/// How old (since the later of the PTY read and the generation's publication)
/// a chunk may be and still be forwarded. The broadcast's own `Lagged` fires
/// only hundreds of kilobytes behind; a consumer slower than this gets one
/// fresh screen instead of the backlog.
pub(super) const STALE_OUTPUT_BUDGET: Duration = Duration::from_millis(250);

/// Has a chunk read `age` ago fallen past [`STALE_OUTPUT_BUDGET`]?
pub(super) fn is_stale(age: Duration) -> bool {
    age > STALE_OUTPUT_BUDGET
}

/// How long a pane in screen mode must print nothing before its stream goes
/// native again.
const SCREENS_QUIET: Duration = Duration::from_millis(300);

/// Shortest stay in screen mode, so a bursty pane does not flap.
const SCREENS_MIN_STAY: Duration = Duration::from_secs(1);

/// Output in one [`FLOOD_WINDOW`] past which a `LAG_SCREENS` stream switches
/// to row diffs before its client falls behind: a full mailbox is noticed only
/// once the transport's send buffer already holds a second or more.
const FLOOD_BYTES: usize = 32 * 1024;

/// The window [`FLOOD_BYTES`] is counted over (320 KB/s).
const FLOOD_WINDOW: Duration = Duration::from_millis(100);

/// A stream showing row diffs while its client lags (`HELLO.LAG_SCREENS`).
#[derive(Debug, Clone, Copy)]
struct Screens {
    entered: tokio::time::Instant,
    last_output: tokio::time::Instant,
}

impl Screens {
    /// When the stream may go native again, if the pane stays quiet.
    fn end(self) -> tokio::time::Instant {
        (self.entered + SCREENS_MIN_STAY).max(self.last_output + SCREENS_QUIET)
    }
}

/// An unanswered gap: the fence and its resync retry budget, which exist
/// only together.
#[derive(Debug)]
struct Gap {
    /// Resync requests already spent on this gap. Bounded by
    /// [`GAP_RESYNC_MAX_ATTEMPTS`].
    attempts: u32,
    /// Absolute response deadline. Unrelated broadcast traffic must not restart
    /// the retry clock and keep a fenced consumer frozen indefinitely.
    deadline: tokio::time::Instant,
}

impl Gap {
    fn opened() -> Self {
        Self {
            attempts: 0,
            deadline: tokio::time::Instant::now() + GAP_RESYNC_RETRY,
        }
    }

    const fn budget_spent(&self) -> bool {
        self.attempts >= GAP_RESYNC_MAX_ATTEMPTS
    }

    /// How long to wait for a response: doubles from [`GAP_RESYNC_RETRY`] to
    /// [`GAP_RESYNC_MAX_BACKOFF`].
    fn retry_delay(&self) -> Duration {
        let step = self.attempts.saturating_sub(1).min(u32::BITS - 1);
        GAP_RESYNC_RETRY
            .saturating_mul(1_u32 << step)
            .min(GAP_RESYNC_MAX_BACKOFF)
    }

    /// Record that a resync request went out; a request inside the current
    /// backoff window or past the budget spends nothing.
    fn note_requested(&mut self) {
        if self.budget_spent() {
            return;
        }
        if self.attempts != 0 && tokio::time::Instant::now() < self.deadline {
            return;
        }
        self.attempts = self.attempts.saturating_add(1);
        self.deadline = tokio::time::Instant::now() + self.retry_delay();
    }

    const fn deadline_elapsed(&self) -> PumpWait {
        if self.budget_spent() {
            PumpWait::GapUnrecoverable
        } else {
            PumpWait::RetryResync
        }
    }
}

/// Where one pump has got to inside the generation it is publishing, and
/// whether that generation may still carry live output.
#[derive(Debug)]
pub(super) struct PumpGeneration {
    /// Highest raw sequence already covered by the published bootstrap.
    published_cut: u64,
    /// Highest raw sequence actually forwarded to the consumer.
    last_forwarded_seq: u64,
    /// Generation every frame this pump emits is labelled with.
    bootstrap_id: BootstrapId,
    /// Cleared by a tombstone and set again once a replacement bootstrap is
    /// published; nothing may be forwarded in between.
    generation_active: bool,
    /// Set when the broadcast drops a window under this pump, cleared when
    /// the replacement generation is published. While set nothing is
    /// forwarded: a skipped `seq` is a `SequenceGap` the client detaches on,
    /// and draining at memory speed is what lets the requested resync arrive.
    /// Independent of [`Self::generation_active`]: a retired pump may also be
    /// fenced.
    gap: Option<Gap>,
    /// When the current generation was published (opened or republished):
    /// the earliest instant [`Self::chunk_age`] measures from.
    published_at: std::time::Instant,
    /// Set while the stream shows row diffs from the pane's actor instead of
    /// raw output; the generation itself stays retired for raw output.
    screens: Option<Screens>,
    /// Output bytes since the start of the current [`FLOOD_WINDOW`].
    burst: (std::time::Instant, usize),
    /// The generation replaced one that had no gap: the pane has another size,
    /// and the client did not fall behind.
    resized: bool,
}

impl PumpGeneration {
    /// Start at the cut the publication gate handed over.
    pub(super) fn opened_at(published_cut: u64, bootstrap_id: BootstrapId) -> Self {
        Self {
            published_cut,
            last_forwarded_seq: published_cut,
            bootstrap_id,
            generation_active: true,
            gap: None,
            published_at: std::time::Instant::now(),
            screens: None,
            burst: (std::time::Instant::now(), 0),
            resized: false,
        }
    }

    /// Count `bytes` of pane output, read `at`; `true` once a window holds a
    /// flood.
    pub(super) fn floods(&mut self, bytes: usize, at: std::time::Instant) -> bool {
        if at.saturating_duration_since(self.burst.0) > FLOOD_WINDOW {
            self.burst = (at, 0);
        }
        self.burst.1 = self.burst.1.saturating_add(bytes);
        self.burst.1 > FLOOD_BYTES
    }

    /// The stream now shows row diffs.
    pub(super) fn enter_screens(&mut self) {
        let now = tokio::time::Instant::now();
        self.screens = Some(Screens {
            entered: now,
            last_output: now,
        });
    }

    /// Is the stream showing row diffs?
    pub(super) const fn in_screens(&self) -> bool {
        self.screens.is_some()
    }

    /// The pane printed: screen mode lasts until it has been quiet a while.
    pub(super) fn note_output(&mut self) {
        if let Some(screens) = &mut self.screens {
            screens.last_output = tokio::time::Instant::now();
        }
    }

    /// The stream is back on raw output.
    pub(super) const fn leave_screens(&mut self) {
        self.screens = None;
    }

    /// Until when a full mailbox is no gap. A window of another size gives
    /// every pane a new screen at once, more than the mailbox holds: its
    /// being full then says nothing of the client, and a pane that printed
    /// meanwhile would be drawn twice.
    pub(super) fn room_until(&self) -> Option<std::time::Instant> {
        self.resized
            .then(|| self.published_at + STALE_OUTPUT_BUDGET)
            .filter(|until| *until > std::time::Instant::now())
    }

    /// How stale a chunk read at `read_at` is: the time since the later of
    /// that read and this generation's publication, since waiting behind the
    /// bootstrap is not the consumer's fault.
    pub(super) fn chunk_age(&self, read_at: std::time::Instant) -> Duration {
        std::time::Instant::now().saturating_duration_since(read_at.max(self.published_at))
    }

    /// The generation label every frame this pump emits carries.
    pub(super) const fn bootstrap_id(&self) -> BootstrapId {
        self.bootstrap_id
    }

    /// Adopt the next generation label ahead of republishing.
    pub(super) const fn set_bootstrap_id(&mut self, bootstrap_id: BootstrapId) {
        self.bootstrap_id = bootstrap_id;
    }

    /// Highest raw sequence actually forwarded, for a tombstone's
    /// `last_valid_seq`.
    pub(super) const fn last_forwarded_seq(&self) -> u64 {
        self.last_forwarded_seq
    }

    /// Is a generation currently published and unretired?
    pub(super) const fn is_active(&self) -> bool {
        self.generation_active
    }

    /// Is this pump waiting on a replacement generation after a gap?
    pub(super) const fn is_fenced(&self) -> bool {
        self.gap.is_some()
    }

    /// May this live delta go on the wire? Not when retired, fenced, or
    /// already covered by the published bootstrap.
    pub(super) const fn forwards(&self, seq: u64) -> bool {
        self.generation_active && self.gap.is_none() && seq > self.published_cut
    }

    /// Record a delta that reached the consumer.
    pub(super) const fn note_forwarded(&mut self, seq: u64) {
        self.last_forwarded_seq = seq;
    }

    /// A tombstone retired the published generation; nothing may be forwarded
    /// until a replacement is published.
    pub(super) const fn retire(&mut self) {
        self.generation_active = false;
    }

    /// Fence the generation before asking for a resync; returns whether one
    /// was already in flight.
    pub(super) fn fence_for_gap(&mut self) -> bool {
        if self.gap.is_some() {
            return true;
        }
        self.gap = Some(Gap::opened());
        false
    }

    /// The ring lapped this fenced pump, maybe over the `Resync` it asked
    /// for. A pane still broadcasting has a live actor, so the window spends
    /// none of the budget; only quiet, unanswered windows do. The deadline
    /// stays put, so the next retry still goes out on time.
    pub(super) const fn refund_lapped_gap(&mut self) {
        if let Some(gap) = &mut self.gap {
            gap.attempts = 0;
        }
    }

    /// Record that a resync request went out for the current gap; a pump
    /// that is not fenced has no gap to spend on.
    pub(super) fn note_resync_requested(&mut self) {
        if let Some(gap) = &mut self.gap {
            gap.note_requested();
        }
    }

    /// The current gap's response window; tests step the paused clock by it.
    #[cfg(test)]
    fn gap_retry_delay(&self) -> Duration {
        self.gap.as_ref().map_or(GAP_RESYNC_RETRY, Gap::retry_delay)
    }

    /// Resync requests this gap has already cost.
    pub(super) const fn gap_attempts(&self) -> u32 {
        match &self.gap {
            Some(gap) => gap.attempts,
            None => 0,
        }
    }

    /// Does a [`ResourceOutput::Resync`] addressed to `audience` replace this
    /// pump's generation? One for everyone (a reflow) always does. One naming
    /// pumps replaces only a named pump that is still fenced or retired, so
    /// every other consumer of the pane keeps its generation; a pump retired
    /// by its own client's reattach must never be revived by someone else's.
    pub(super) fn takes_resync(&self, audience: &ResyncAudience, pump: ResyncTarget) -> bool {
        match audience {
            ResyncAudience::Everyone => true,
            ResyncAudience::Only(_) => {
                (self.gap.is_some() || !self.generation_active) && audience.includes(pump)
            }
        }
    }

    /// Restart the staleness clock once a bootstrap and replay are handed off.
    pub(super) fn restart_staleness_clock(&mut self) {
        self.published_at = std::time::Instant::now();
    }

    /// A replacement generation is published at `base_seq`: unfence, reactivate
    /// and re-anchor the sequence expectation.
    pub(super) fn republished_at(&mut self, base_seq: u64) {
        self.published_cut = base_seq;
        self.last_forwarded_seq = base_seq;
        self.generation_active = true;
        self.resized = self.gap.take().is_none();
        self.published_at = std::time::Instant::now();
    }
}

/// What one turn of waiting on the pane's broadcast produced.
pub(super) enum PumpWait {
    /// Natural close requests a fresh final capture before ending the pump.
    FinalDrain,
    /// Dispatch this broadcast result.
    Event(Result<ResourceOutput, tokio::sync::broadcast::error::RecvError>),
    /// A fenced pump's backoff elapsed with no replacement generation: ask
    /// again.
    RetryResync,
    /// The gap spent its whole request budget without an answer.
    GapUnrecoverable,
    /// The pane went quiet in screen mode: go native again.
    LeaveScreens,
}

/// The next broadcast event for a pump; a fenced pump's wait is bounded by
/// its retry deadline. `recv` is cancel-safe, so the timeout drops nothing.
pub(super) async fn next_event(
    generation: &PumpGeneration,
    output_rx: &mut tokio::sync::broadcast::Receiver<ResourceOutput>,
) -> PumpWait {
    if let Some(screens) = generation.screens {
        let end = screens.end();
        if tokio::time::Instant::now() >= end {
            return PumpWait::LeaveScreens;
        }
        return tokio::time::timeout_at(end, output_rx.recv())
            .await
            .map_or(PumpWait::LeaveScreens, PumpWait::Event);
    }
    let Some(gap) = &generation.gap else {
        return PumpWait::Event(output_rx.recv().await);
    };
    // timeout_at polls its inner future first; a perpetually ready broadcast
    // could otherwise win even after the absolute deadline has expired.
    if tokio::time::Instant::now() >= gap.deadline {
        return gap.deadline_elapsed();
    }
    let Ok(received) = tokio::time::timeout_at(gap.deadline, output_rx.recv()).await else {
        return gap.deadline_elapsed();
    };
    PumpWait::Event(received)
}

#[cfg(test)]
mod tests;
