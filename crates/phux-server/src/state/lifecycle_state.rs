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
