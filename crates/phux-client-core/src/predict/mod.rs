//! Predictive local echo: Mosh-class latency hiding.
//!
//! The client paints a guess of what the server will echo, decorated with
//! an underline (dim would collide with apps that paint faint text), and
//! reconciles it cell by cell when authoritative output arrives.
//!
//! - [`PredictionState`] queues guesses and the cursor estimate that
//!   anchors them. Predicted: single grapheme clusters of width 1 or 2
//!   without Ctrl/Alt/Super, Backspace and Ctrl-U bounded by the learned
//!   prompt boundary (the column where typing began on this row), Enter
//!   past column 0, and arrows over a known glyph. Everything else is
//!   sent upstream without a local echo.
//! - [`reconcile_terminal_output_per_cell_at`] confirms, keeps, or drops the
//!   queue (a contradiction drops the whole suffix).
//! - [`render_overlay`] writes the displayable guesses as VT.
//!
//! On the alternate screen display is confirmation-gated:
//! nothing shows until a non-blank insert is confirmed, so apps that never
//! echo (htop, less, vim normal mode) never show a ghost. Mode-changing
//! input kills that evidence; Enter suspends the burst. Repeated
//! contradictions or an overdue front guess hide the overlay on either
//! screen. The feature is off by default ([`PredictiveConfig`]).

mod deadline;
mod overlay;
mod reconcile;
mod state;

pub use overlay::render_overlay;
pub use reconcile::{ReconcileStats, reconcile_terminal_output_per_cell_at};
pub use state::{Prediction, PredictionKind, PredictionOutcome, PredictionState, PredictiveConfig};

#[cfg(test)]
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};

/// A plain press of the key that types `s`.
#[cfg(test)]
fn key_text(s: &str) -> KeyEvent {
    KeyEvent {
        action: KeyAction::Press,
        key: PhysicalKey::A,
        mods: ModSet::empty(),
        consumed_mods: ModSet::empty(),
        composing: false,
        text: Some(s.to_owned()),
        unshifted_codepoint: s.chars().next().map(u32::from),
    }
}

/// A press of the named key `k` under `mods`, carrying no text.
#[cfg(test)]
const fn key_named(k: PhysicalKey, mods: ModSet) -> KeyEvent {
    KeyEvent {
        action: KeyAction::Press,
        key: k,
        mods,
        consumed_mods: ModSet::empty(),
        composing: false,
        text: None,
        unshifted_codepoint: None,
    }
}
