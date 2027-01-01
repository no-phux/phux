use std::ops::ControlFlow;

use super::{
    Bytes, EncodedInputRequest, MAX_INPUT_COALESCE, MAX_PTY_COALESCE, MAX_PTY_COALESCE_BYTES,
    PtyBurst, PtyEvent, ResourceOutput, TerminalActor, TerminalInput, debug, error, join_pty_burst,
    mpsc,
};
use phux_terminal_api::actor::Turn;

impl TerminalActor {
    /// Service one encoded-input wakeup plus up to [`MAX_INPUT_COALESCE`]
    /// already-queued requests. A size that was asked for before a request
    /// came in goes first, so each waits for one burst of output and one reflow
    /// at most, however many sizes were asked for, and input never holds up a size.
    pub(in crate::actor) fn service_encoded_input_batch(&mut self, request: EncodedInputRequest) {
        phux_perf::echo_hop::record("actor");
        self.service_size_before(request.turn());
        self.service_encoded_input(request);
        for _ in 1..MAX_INPUT_COALESCE {
            match self.process.encoded_input_rx.try_recv() {
                Ok(next) => {
                    phux_perf::echo_hop::record("actor");
                    self.service_size_before(next.turn());
                    self.service_encoded_input(next);
                }
                Err(_) => break,
            }
        }
    }

    /// Whoever resizes and then types expects the program to have the size
    /// when it reads the keys.
    fn service_size_before(&mut self, turn: Option<Turn>) {
        let size = turn.and_then(|turn| self.resize_rx.take_geometry_before(turn));
        if let Some(size) = size {
            self.service_resize_request(size);
        }
    }

    /// Service one inline-input wakeup plus queued followers.
    pub(super) fn service_input_batch(&mut self, input: &TerminalInput) {
        self.service_input(input);
        for _ in 1..MAX_INPUT_COALESCE {
            match self.process.input_rx.try_recv() {
                Ok(next) => self.service_input(&next),
                Err(_) => break,
            }
        }
    }

    /// Ingest one PTY event: a bounded coalesced write and broadcast, or EOF.
    /// `Break` means the output sequence is exhausted; the PTY is torn down.
    pub(in crate::actor) async fn service_pty_event(
        &mut self,
        evt: Option<PtyEvent>,
    ) -> ControlFlow<()> {
        let Some(PtyEvent::Bytes {
            chunk: first,
            read_at,
        }) = evt
        else {
            if evt.is_none() && self.reader_stopped() {
                return ControlFlow::Continue(());
            }
            self.leave = crate::actor::leave::Leave::No;
            // `Some(PtyEvent::Eof)` or a dropped sender (`None`).
            self.handle_pty_eof().await;
            return ControlFlow::Continue(());
        };
        let Some(burst) = self.take_in_burst(first, read_at) else {
            error!("resource output sequence exhausted");
            self.process.shutdown_pty().await;
            return ControlFlow::Break(());
        };
        if burst.saw_eof {
            self.handle_pty_eof().await;
        } else if burst.hit_byte_cap {
            // Capped with more queued: yield so input and sibling tasks run.
            let yield_started = std::time::Instant::now();
            tokio::task::yield_now().await;
            crate::perf::PTY_YIELD_WAIT.record_elapsed(yield_started);
        }
        ControlFlow::Continue(())
    }

    /// Take in one burst of the output that waits, ahead of a reflow: the
    /// program wrote it for the size that is still there.
    // ponytail: one burst, so a flood holds a size up no longer than it holds
    // up a key. What waits behind that, or is still in the kernel, is laid out
    // at the new size.
    pub(in crate::actor) fn take_in_queued_output(&mut self) {
        let Some(output) = self.process.pty_rx.as_mut() else {
            return;
        };
        let saw_eof = match output.try_recv() {
            Ok(PtyEvent::Bytes { chunk, read_at }) => self
                .take_in_burst(chunk, read_at)
                .is_some_and(|burst| burst.saw_eof),
            Ok(PtyEvent::Eof) => true,
            Err(_) => false,
        };
        // The end is the last event. A closed queue says it again, to the loop,
        // which can wait for the program.
        if saw_eof && let Some(output) = self.process.pty_rx.as_mut() {
            output.close();
        }
    }

    /// Write `first` and what is queued behind it to the terminal, and tell
    /// everyone, which leaves the burst's payload empty. `None`: the output sequence is exhausted.
    fn take_in_burst(&mut self, first: Bytes, read_at: std::time::Instant) -> Option<PtyBurst> {
        phux_perf::echo_hop::record("main");
        crate::perf::PTY_QUEUE_WAIT.record_elapsed(read_at);
        // Server-side echo latency; slower than the ceiling means the
        // program did not echo.
        if let Some(input_at) = self.process.last_input_at.take() {
            let since_input = input_at.elapsed();
            if since_input < crate::perf::ECHO_SAMPLE_CEILING {
                crate::perf::ECHO_SERVER.record_duration(since_input);
            }
        }
        let now = std::time::Instant::now();
        let inline_key = self.process.pty.as_ref();
        if let Some(echo) = inline_key.and_then(|pty| pty.fast.echo().output(now))
            && echo < crate::perf::ECHO_SAMPLE_CEILING
        {
            crate::perf::ECHO_INLINE.record_duration(echo);
        }
        self.process.last_output_at.set(Some(now));
        let mut burst = self.coalesce_pty_burst(first);
        crate::perf::PTY_BURST_BYTES.record_len(burst.payload.len());
        crate::perf::PTY_BURST_CHUNKS.record(burst.chunks);
        debug!(
            bytes = burst.payload.len(),
            "vt_write: PTY chunk(s) -> Terminal"
        );
        let seq = self.core.next_seq()?;
        self.ingest_pty_payload(&burst.payload);
        let _ = self.core.output_tx.send(ResourceOutput::Live {
            seq,
            bytes: std::mem::take(&mut burst.payload),
            at: read_at,
        });
        Some(burst)
    }

    /// [`Self::service_pty_event`] for a fixture that runs no runtime:
    /// whether it finished without waiting.
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::actor) fn service_pty_event_now(&mut self, evt: PtyEvent) -> bool {
        use futures_util::FutureExt as _;
        self.service_pty_event(Some(evt)).now_or_never().is_some()
    }

    /// Coalesce chunks queued behind `first` into one write and broadcast.
    /// A lone chunk is copy-free; the drain stops at the chunk cap, EOF, or
    /// before a chunk that would cross `MAX_PTY_COALESCE_BYTES`.
    pub(super) fn coalesce_pty_burst(&mut self, first: Bytes) -> PtyBurst {
        let mut queued = std::mem::take(&mut self.pty_burst);
        let mut total = first.len();
        let mut saw_eof = false;
        let mut hit_byte_cap = false;
        for _ in 0..MAX_PTY_COALESCE {
            // The first chunk always lands; only coalescing is capped.
            if total >= MAX_PTY_COALESCE_BYTES {
                hit_byte_cap = true;
                break;
            }
            match self.process.pty_rx.as_mut().map(mpsc::Receiver::try_recv) {
                Some(Ok(PtyEvent::Bytes { chunk: more, .. })) => {
                    total += more.len();
                    queued.push(more);
                }
                // Flush coalesced bytes, then handle EOF.
                Some(Ok(PtyEvent::Eof)) => {
                    saw_eof = true;
                    break;
                }
                // Empty or disconnected (EOF arrives on the next wakeup).
                _ => break,
            }
        }
        let chunks = 1 + queued.len() as u64;
        let payload = join_pty_burst(first, &queued, total);
        queued.clear();
        self.pty_burst = queued;
        PtyBurst {
            payload,
            chunks,
            saw_eof,
            hit_byte_cap,
        }
    }

    /// Write one coalesced payload into the canonical `Terminal` and fan out
    /// everything derived from it (encoder snapshot, dirty bits, semantic
    /// events). The engine answers queries itself,
    /// in byte order, through `on_pty_write`. The encoder snapshot is
    /// recaptured every chunk (a handful of mode reads) and published only
    /// when it changed.
    pub(super) fn ingest_pty_payload(&mut self, payload: &Bytes) {
        // Three samples, three clock reads. Drop guards around the same
        // intervals read the clock again on the way out and fold that probe
        // into `pty.vt_apply`.
        self.observe_resume(payload);
        self.observe_program_resume(payload);
        self.observe_icon(payload);
        let started = std::time::Instant::now();
        self.changing().vt_write(payload);
        self.unfinished.wrote(payload);
        let parsed = std::time::Instant::now();
        self.publish_input_snapshot();
        self.agent_dirty_since_detect = true;
        if let Some(keep) = &mut self.keep {
            keep.touch(started);
        }
        self.owe_packing();
        self.source_events();
        let done = std::time::Instant::now();
        crate::perf::PTY_VT_PARSE.record_duration(parsed.saturating_duration_since(started));
        crate::perf::PTY_POST_APPLY.record_duration(done.saturating_duration_since(parsed));
        crate::perf::PTY_VT_APPLY.record_duration(done.saturating_duration_since(started));
    }
}
