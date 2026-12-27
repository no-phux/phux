//! Dedicated input lane (ADR-0044): input routing and encoding on its own OS
//! thread, so a large output broadcast and a keystroke do not compete for the
//! runtime's one core. Every handoff spends a pane input credit (ADR-0144),
//! so the lane's `try_send` always has room.
//!
//! * A client's `INPUT_*`, `ROUTE_INPUT`, and `APPLY_INPUT` share one FIFO,
//!   so they reach a pane in wire order.
//! * Subscription and input-lease gates (ADR-0033) are re-checked under the
//!   state lock at delivery; `ACQUIRE_INPUT`/`RELEASE_INPUT` run inline.
//! * `APPLY_INPUT`'s PTY verdict is awaited off-lane (`acknowledged`).
//! * Only local ids reach the lane; satellite ids stay on the main thread.
//! * Accepted key, mouse, and paste input emits an unjournaled
//!   `input_activity` to other subscribers, at most once per 250 ms per pane.

mod acknowledged;
mod credit;
mod encode;
mod handle;
mod host;
mod lane;
mod process;
mod receipt;

#[cfg(any(test, feature = "testing"))]
pub(crate) use self::lane::StagedLane;
#[cfg(doc)]
use phux_terminal_api::input::LaneEncoder;

#[cfg(test)]
mod tests;
