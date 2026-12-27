//! The server process's own lifetime: its incarnation, open-connection count
//! and idle clock, self-exit arming, viewport stamps, and upgrade context.
//!
//! * Last-session self-exit is armed only after a client interaction, so a
//!   freshly spawned server whose seed pane dies stays alive.
//! * Idle exit (ADR-0063): `live_connections` and `idle_since` are one
//!   clock, written together only by the open/close methods.
//!
//! Policies that read these live in the runtime, through
//! [`ServerState::lifecycle`]. Everything is sync.

use std::os::fd::RawFd;
use std::path::PathBuf;
use tokio::time::Instant;

use super::ServerIncarnation;

/// Everything scoped to the server process.
#[derive(Debug)]
pub(crate) struct Lifecycle {
    /// Random identity for this in-memory state incarnation.
    server_incarnation: ServerIncarnation,
    /// Whether last-session self-exit is armed (by an attach or a headless
    /// session create).
    has_served_client: bool,
    /// Monotonic viewport-announcement stamp, so cell-pixel resolution can
    /// prefer the newest report. `pub(super)` for a disjoint-field borrow.
    pub(super) viewport_clock: u64,
    /// Upgrade context (ADR-0032): listener fd, socket path, and runtime
    /// flags to re-pass to the re-exec'd image.
    upgrade_ctx: Option<(RawFd, PathBuf, crate::runtime::RuntimeFlags)>,
    /// Open connections on every transport (not attached clients: one-shot
    /// verbs connect without attaching).
    live_connections: u32,
    /// When connections last dropped to zero; `None` while any is open.
    /// Starts at construction, so a never-dialed server is idle from birth.
    idle_since: Option<Instant>,
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self::new()
    }
}

impl Lifecycle {
    /// A fresh process lifetime with a random incarnation.
    #[must_use]
    pub(super) fn new() -> Self {
        Self {
            server_incarnation: ServerIncarnation::random(),
            has_served_client: false,
            viewport_clock: 0,
            upgrade_ctx: None,
            live_connections: 0,
            // Idle from startup.
            idle_since: Some(Instant::now()),
        }
    }
}
