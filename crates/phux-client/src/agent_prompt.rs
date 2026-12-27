//! Acknowledged input delivery to an agent (ADR-0053, ADR-0076): the client
//! half of `phux agent prompt` and `phux agent send-keys`.
//!
//! `APPLY_INPUT`'s `OK` means every byte was written and flushed into the
//! pane's tty input queue: more than `ROUTE_INPUT` attests, less
//! than consumption. Admission is per Terminal and held across a 5 s
//! completion wait, so the submit deadline and the `RESOURCE_EXHAUSTED`
//! backoff both outlast it; only a concurrent write to the same pane collides,
//! and prompts to different panes proceed in parallel.
//!
//! Two rules never soften: a retry reuses the caller's operation id (a fresh
//! id is exactly the duplicate this exists to prevent), and
//! `INPUT_DELIVERY_UNKNOWN` is terminal (recover by reading the pane). The
//! `--wait` half reuses [`crate::agent_wait`]'s [`EdgeTracker`], seeded only
//! after the `APPLY_INPUT` result on the one subscribed connection, so a
//! pre-write transition cannot satisfy it (ADR-0076 point 6).

use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::PasteTrust;
#[cfg(test)]
use phux_protocol::wire::frame::{CommandResult, ErrorCode};

mod outcome;
mod verdict;

pub use outcome::{PromptError, PromptOutcome};
pub use verdict::{Delivery, Refusal, classify};

/// Inline prompt-text ceiling, in bytes.
///
/// Bound by the tty input queue, not the 64 KiB wire cap: a larger write can
/// block on an agent that is not draining and read as unknown.
pub(crate) const MAX_PROMPT_BYTES: usize = 4096;

/// The events one prompt submits: `[Paste(trusted, text), Key(Enter)]`.
///
/// One batch with `Enter` last ([`crate::send_keys::submit_events`]), so a
/// partial write can only drop the submission, never submit a truncated
/// prompt.
#[must_use]
pub fn prompt_events(text: &str) -> Vec<InputEvent> {
    crate::send_keys::submit_events(text.as_bytes().to_vec(), PasteTrust::Trusted)
}

/// Refuse empty, multi-line, or oversized prompt text before connecting.
///
/// # Errors
///
/// Returns the [`Refusal`] the text earned; nothing is written in any case.
pub fn validate_prompt_text(text: &str) -> Result<(), Refusal> {
    if text.is_empty() {
        return Err(Refusal::EmptyText);
    }
    let newlines = text.bytes().filter(|byte| *byte == b'\n').count();
    if newlines > 0 {
        return Err(Refusal::MultilineText { newlines });
    }
    if text.len() > MAX_PROMPT_BYTES {
        return Err(Refusal::TooLarge {
            unit: "bytes",
            measured: text.len(),
            limit: MAX_PROMPT_BYTES,
            wire: false,
        });
    }
    Ok(())
}

/// Refuse a batch over either `APPLY_INPUT` wire cap as a local usage error,
/// never splitting it (`docs/protocol.md#input`).
///
/// The rule is
/// [`phux_client_core::input_replay::validate_apply_input_batch`], the same
/// one the replay journal applies.
///
/// # Errors
///
/// Returns [`Refusal::TooLarge`] with `wire: true` for either cap.
pub fn validate_batch(events: &[InputEvent]) -> Result<(), Refusal> {
    use phux_client_core::input_replay::{BatchTooLarge, validate_apply_input_batch};

    validate_apply_input_batch(events).map_err(|too_large| {
        let (unit, measured, limit) = match too_large {
            BatchTooLarge::Events { measured, limit } => ("events", measured, limit),
            BatchTooLarge::Bytes { measured, limit } => ("bytes", measured, limit),
        };
        Refusal::TooLarge {
            unit,
            measured,
            limit,
            wire: true,
        }
    })
}

#[cfg(test)]
mod tests;
