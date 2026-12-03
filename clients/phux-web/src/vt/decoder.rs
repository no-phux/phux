//! The staged GHOSTSNP snapshot decoder.

use std::rc::Rc;

use js_sys::Function;
use phux_protocol::snapshot_framing::{HistoryFraming, HistoryUnit, snapshot_ready_end};

use super::abi::*;
use super::browser_history::BrowserHistory;
use super::{Terminal, Vt, check_status, to_wasm_usize};

impl Vt {
    /// Construct a staged GHOSTSNP decoder (see [`NativeDecoder`]).
    /// `max_bytes` bounds both the staged unit and the parser continuation
    /// READY may restore.
    ///
    /// # Errors
    /// [`NativeCodecError::Unavailable`] when the engine cannot decode
    /// snapshots, or the engine's status when it refuses the decoder.
    pub fn native_decoder(
        self: &Rc<Self>,
        max_bytes: usize,
    ) -> Result<NativeDecoder, NativeCodecError> {
        if !self.native_snapshot_available() {
            return Err(NativeCodecError::Unavailable);
        }
        self.snapshot_decoder(max_bytes)
    }

    fn snapshot_decoder(
        self: &Rc<Self>,
        max_bytes: usize,
    ) -> Result<NativeDecoder, NativeCodecError> {
        let abi = self
            .snapshot
            .as_ref()
            .ok_or(NativeCodecError::Unavailable)?;
        let continuation = to_wasm_usize(max_bytes)?;
        let reader = self.alloc_zeroed(READER_SIZE)?;
        self.w_u32(reader, abi.reader_index);
        let slot = match self.alloc_zeroed(4) {
            Ok(slot) => slot,
            Err(error) => {
                self.wasm_free(reader, READER_SIZE);
                return Err(error);
            }
        };
        // The decoder stores its own copy of the reader struct.
        let status = self.call_i32(&abi.decoder_new, &[0.0, f64::from(slot), f64::from(reader)]);
        let handle = self.r_u32(slot);
        self.wasm_free(reader, READER_SIZE);
        let decoder = NativeDecoder {
            vt: Rc::clone(self),
            handle,
            staged: Vec::new(),
            max_bytes,
            terminal: None,
            state: DecoderState::Collecting,
            framing: HistoryFraming::default(),
            browser_history: BrowserHistory::default(),
        };
        let result = status
            .and_then(|status| check_status(status, 0))
            .and_then(|()| {
                if handle == 0 {
                    return Err(NativeCodecError::InvalidHandle);
                }
                self.w_u32(slot, continuation);
                let option = SNAPSHOT_DECODER_OPT_MAX_CONTINUATION_BYTES;
                let args = [f64::from(handle), option, f64::from(slot)];
                check_status(self.call_i32(&abi.decoder_set, &args)?, 0)
            });
        self.wasm_free(slot, 4);
        result.map(|()| decoder)
    }

    /// Encode a tiny terminal with the engine and decode it back through
    /// the reader, the whole path a native bootstrap takes.
    pub(super) fn snapshot_round_trip(self: &Rc<Self>, encode: &Function) -> bool {
        let source = self.terminal(2, 2);
        source.write(b"ok");
        let Some(snapshot) = self.allocated_bytes(|out_ptr, out_len| {
            let args = [
                f64::from(source.term),
                0.0,
                f64::from(out_ptr),
                f64::from(out_len),
            ];
            self.status(encode, &args)
        }) else {
            return false;
        };
        let Some(ready) = snapshot_ready_end(&snapshot) else {
            return false;
        };
        let Ok(mut decoder) = self.snapshot_decoder(snapshot.len()) else {
            return false;
        };
        decoder.feed(&snapshot[..ready]).is_ok()
            && decoder
                .ready()
                .is_ok_and(|terminal| terminal.rows_text().first().is_some_and(|row| row == "ok"))
            && decoder.feed(&snapshot[ready..]).is_ok()
            && matches!(decoder.next_checked(0), Ok(None))
    }
}

/// Typed failure from an engine call or the native snapshot decoder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeCodecError {
    /// The engine cannot decode the official snapshot codec.
    Unavailable,
    /// A host-to-engine call threw or returned a non-numeric value.
    Host(String),
    /// The engine rejected a call or the snapshot bytes.
    Status {
        /// Exact libghostty result code.
        code: i32,
        /// Bytes the engine read from the staged unit before failing.
        consumed: usize,
    },
    /// A configured or submitted size exceeds its bound or wasm32.
    LimitExceeded,
    /// The module allocator returned null.
    OutOfMemory,
    /// The module returned a null decoder or terminal handle.
    InvalidHandle,
    /// Invalid unit CRC/framing, mismatched transport rows, or too many pending
    /// HISTORY manifests (maximum two).
    InvalidUnit,
    /// The decoder was driven out of order, after FINISH, or after a failure.
    InvalidState,
}

impl std::fmt::Display for NativeCodecError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("native snapshot codec unavailable"),
            Self::Host(message) => write!(formatter, "snapshot host call failed: {message}"),
            Self::Status { code, consumed } => {
                write!(formatter, "snapshot status {code} after {consumed} bytes")
            }
            Self::LimitExceeded => formatter.write_str("snapshot limit exceeded"),
            Self::OutOfMemory => formatter.write_str("snapshot engine allocation failed"),
            Self::InvalidHandle => formatter.write_str("snapshot engine returned a null handle"),
            Self::InvalidUnit => formatter.write_str("staged bytes are not one snapshot unit"),
            Self::InvalidState => formatter.write_str("snapshot decoder used out of order"),
        }
    }
}

impl std::error::Error for NativeCodecError {}

/// Rows one history unit delivered. Image payload units report zero rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryProgress {
    /// Whether a history page or image pixels were authenticated.
    pub kind: HistoryProgressKind,
    /// Rows the authenticated PAGE carried (zero for image pixels).
    pub authenticated_rows: usize,
    /// Rows retained; zero after budget drops, resize, live reset, or
    /// explicit history clear.
    pub rows: usize,
    /// Pages left in this screen's HISTORY sequence; zero for image progress.
    pub remaining: u32,
}

/// The kind of a successful incremental snapshot step (neither means FINISH).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryProgressKind {
    /// One history page; unsupported Kitty placements were CRC-checked/skipped.
    Page,
    /// One Kitty image/frame's pixels, CRC-checked then skipped by this driver.
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DecoderState {
    Collecting,
    Ready,
    Finished,
    Failed,
}

/// GHOSTSNP decoder for the freestanding, graphics-disabled engine.
///
/// Feed READY fragments with [`Self::feed`], then call [`Self::ready`]. Feed
/// each history unit and call [`Self::next_checked`] until FINISH. Complete
/// CRC/framing validation precedes mutation. Unsupported pixels/placements
/// are skipped; at most two HISTORY manifests wait for PAGE or FINISH in fixed
/// storage. Engine calls consume exactly their prepared bytes. Failure poisons
/// the decoder; the READY terminal stays renderable.
pub struct NativeDecoder {
    vt: Rc<Vt>,
    handle: u32,
    staged: Vec<u8>,
    max_bytes: usize,
    terminal: Option<Terminal>,
    state: DecoderState,
    framing: HistoryFraming,
    browser_history: BrowserHistory,
}

impl NativeDecoder {
    /// Append a fragment to the staged unit.
    ///
    /// # Errors
    /// [`NativeCodecError::LimitExceeded`] past the decoder's byte bound,
    /// [`NativeCodecError::InvalidState`] after FINISH or a failure.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), NativeCodecError> {
        if matches!(self.state, DecoderState::Finished | DecoderState::Failed) {
            return Err(NativeCodecError::InvalidState);
        }
        if self
            .staged
            .len()
            .checked_add(bytes.len())
            .is_none_or(|total| total > self.max_bytes)
        {
            return Err(NativeCodecError::LimitExceeded);
        }
        self.staged
            .try_reserve(bytes.len())
            .map_err(|_| NativeCodecError::OutOfMemory)?;
        self.staged.extend_from_slice(bytes);
        Ok(())
    }

    /// Heap bytes the staged unit holds.
    #[must_use]
    pub fn staged_capacity(&self) -> usize {
        self.staged.capacity()
    }

    /// The renderable terminal, from READY on.
    #[must_use]
    pub fn terminal(&self) -> Option<&Terminal> {
        self.terminal.as_ref()
    }

    /// Decode the staged prefix through its authenticated READY record.
    ///
    /// # Errors
    /// The engine status for malformed or truncated input,
    /// [`NativeCodecError::InvalidUnit`] when bytes follow READY, and
    /// [`NativeCodecError::InvalidState`] when not called exactly once first.
    pub fn ready(&mut self) -> Result<&Terminal, NativeCodecError> {
        if self.state != DecoderState::Collecting {
            return Err(NativeCodecError::InvalidState);
        }
        self.state = DecoderState::Failed;
        let vt = Rc::clone(&self.vt);
        let abi = vt.snapshot.as_ref().ok_or(NativeCodecError::Unavailable)?;
        let slot = vt.alloc_zeroed(4)?;
        let (status, consumed, len) = abi.with_source(std::mem::take(&mut self.staged), || {
            vt.call_i32(
                &abi.decoder_ready,
                &[f64::from(self.handle), f64::from(slot)],
            )
        });
        let term = vt.r_u32(slot);
        vt.wasm_free(slot, 4);
        // Own a transferred terminal first, so every failure below frees it.
        let terminal = (term != 0).then(|| vt.terminal_from_handle(term));
        check_status(status?, consumed)?;
        if consumed != len {
            return Err(NativeCodecError::InvalidUnit);
        }
        self.state = DecoderState::Ready;
        Ok(self
            .terminal
            .insert(terminal.ok_or(NativeCodecError::InvalidHandle)?))
    }

    /// Decode the staged history unit, which must carry `expected_rows`
    /// rows (zero for image pixels or FINISH). `Ok(None)` means FINISH was
    /// authenticated; image pixels return `Some` with zero rows.
    ///
    /// CRC, framing, and row-count rejection happens before engine mutation.
    /// Engine semantic errors are not transactional.
    ///
    /// # Errors
    /// [`NativeCodecError::InvalidUnit`] for a malformed or mismatched unit,
    /// including corrupt record CRCs, and
    /// [`NativeCodecError::InvalidState`] before READY or after FINISH.
    pub fn next_checked(
        &mut self,
        expected_rows: usize,
    ) -> Result<Option<HistoryProgress>, NativeCodecError> {
        if self.state != DecoderState::Ready {
            return Err(NativeCodecError::InvalidState);
        }
        self.state = DecoderState::Failed;
        let unit = std::mem::take(&mut self.staged);
        let mut framing = self.framing;
        let (expected, _) = framing
            .prepare(&unit)
            .filter(|(unit, _)| unit.rows() == expected_rows)
            .ok_or(NativeCodecError::InvalidUnit)?;
        self.framing = framing;
        let Some(unit) = self.browser_history.stage(unit, expected)? else {
            self.state = DecoderState::Ready;
            return Ok(Some(image_progress()));
        };
        if self.decode_history_unit(unit)? != (expected == HistoryUnit::Finish) {
            return Err(NativeCodecError::InvalidUnit);
        }
        if expected == HistoryUnit::Finish {
            self.state = DecoderState::Finished;
            return Ok(None);
        }
        let progress = self.history_progress(expected)?;
        self.state = DecoderState::Ready;
        Ok(Some(progress))
    }

    /// Decode exactly the staged bytes, keeping engine errors distinct from
    /// trailing bytes and a FINISH/progress mismatch.
    fn decode_history_unit(&self, unit: Vec<u8>) -> Result<bool, NativeCodecError> {
        let vt = &*self.vt;
        let abi = vt.snapshot.as_ref().ok_or(NativeCodecError::Unavailable)?;
        let (status, consumed, len) = abi.with_source(unit, || {
            vt.call_i32(&abi.decoder_next, &[f64::from(self.handle)])
        });
        let status = status?;
        let finished = status == GHOSTTY_NO_VALUE;
        if !finished {
            check_status(status, consumed)?;
        }
        if consumed != len {
            return Err(NativeCodecError::InvalidUnit);
        }
        Ok(finished)
    }

    fn history_progress(&self, unit: HistoryUnit) -> Result<HistoryProgress, NativeCodecError> {
        match (unit, self.progress(SNAPSHOT_DECODER_DATA_PROGRESS_KIND)?) {
            (HistoryUnit::Page { rows, .. }, SNAPSHOT_PROGRESS_PAGE) => Ok(HistoryProgress {
                kind: HistoryProgressKind::Page,
                authenticated_rows: rows,
                rows: self.progress(SNAPSHOT_DECODER_DATA_PROGRESS_ROWS)? as usize,
                remaining: self.progress(SNAPSHOT_DECODER_DATA_PROGRESS_REMAINING)?,
            }),
            _ => Err(NativeCodecError::InvalidUnit),
        }
    }

    /// One u32-sized progress value (`usize` and `uint32_t` on wasm32).
    fn progress(&self, data: f64) -> Result<u32, NativeCodecError> {
        let vt = &*self.vt;
        let abi = vt.snapshot.as_ref().ok_or(NativeCodecError::Unavailable)?;
        let out = vt.alloc_zeroed(4)?;
        let status = vt.call_i32(
            &abi.decoder_get,
            &[f64::from(self.handle), data, f64::from(out)],
        );
        let value = vt.r_u32(out);
        vt.wasm_free(out, 4);
        check_status(status?, 0)?;
        Ok(value)
    }
}

fn image_progress() -> HistoryProgress {
    HistoryProgress {
        kind: HistoryProgressKind::Image,
        authenticated_rows: 0,
        rows: 0,
        remaining: 0,
    }
}

impl Drop for NativeDecoder {
    fn drop(&mut self) {
        // Free the decoder, which borrows the READY terminal's handle,
        // before the `terminal` field drops.
        if let Some(abi) = self.vt.snapshot.as_ref()
            && self.handle != 0
        {
            let _ = self.vt.call(&abi.decoder_free, &[f64::from(self.handle)]);
        }
    }
}
