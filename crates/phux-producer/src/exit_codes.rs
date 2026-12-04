//! The exit statuses a producer refuses with. The `phux` binary's
//! `exit_codes` table is canonical and asserts these agree with it.

/// Generic failure (`ExitCode::FAILURE`).
pub const EXIT_FAILURE: u8 = 1;

/// Usage error, or the request was refused.
pub const EXIT_USAGE: u8 = 2;
