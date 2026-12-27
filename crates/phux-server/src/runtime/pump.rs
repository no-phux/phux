//! Shared per-generation state for the pane output pumps (the ATTACH pump in
//! [`crate::runtime::apps::terminal::attach`] and the `ATTACH_RESOURCE` pump in
//! [`crate::runtime::commands`]).
//!
//! [`PumpGeneration`] keeps its flags private so no pump can put a live delta
//! on the wire without asking [`PumpGeneration::forwards`].

use std::time::Duration;

/// First wait for a replacement generation before asking again: well above
/// the actor's resync debounce, so a coalescing resync never looks lost.
const GAP_RESYNC_RETRY: Duration = Duration::from_millis(500);
const _: () = assert!(
    GAP_RESYNC_RETRY.as_millis() >= crate::resource::RESIZE_RESYNC_DEBOUNCE.as_millis() * 4
);

#[cfg(test)]
mod tests;
