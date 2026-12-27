//! Fatal-signal terminal restore.
//!
//! MODIFIED FROM UPSTREAM (`xai-crash-handler`, Apache-2.0): trimmed to the
//! terminal-restore entry points. See the Cargo.toml header.
//!
//! A fatal signal does not unwind, so neither `Drop` nor the panic hook runs.
//! On Unix, SIGBUS/SIGSEGV/SIGABRT are hooked via `sigaction(2)` on an
//! alternate signal stack; the handler restores the terminal and re-raises
//! with default disposition, so exit status and core dumps are unchanged.
//! Every entry point is a no-op on non-Unix targets.

mod handler;
pub mod terminal;

/// Install a SIGSEGV/SIGBUS/SIGABRT handler that restores the terminal, then
/// re-raises with default disposition (preserving core dumps).
///
/// Snapshots the current termios, so call it *before* entering raw mode.
/// Allocates an alternate signal stack (once per process) so the handler
/// still runs after a stack overflow. Starts in termios-only mode; call
/// [`enable_terminal_escape_restore`] once the alt screen is up.
///
/// No-op on non-Unix targets.
pub fn install_terminal_restore_only() {
    handler::install_terminal_restore_only();
}

/// Upgrade the SIGSEGV/SIGBUS/SIGABRT handlers to also write the DEC
/// private-mode resets in [`terminal::RESTORE_SEQ`]. Call when TUI modes are
/// enabled.
pub fn enable_terminal_escape_restore() {
    handler::enable_terminal_escape_restore();
}

/// Write `leave` to stdout if SIGINT, SIGTERM, or SIGHUP kills the process
/// before [`disarm_interrupt_leave`], then die by that signal as usual.
///
/// For a process that inherited terminal state it must hand back (an alt
/// screen another process left up) before it has its own signal arms.
/// No-op on non-Unix targets.
pub fn arm_interrupt_leave(leave: &'static [u8]) {
    handler::arm_interrupt_leave(leave);
}

/// Stop owing the bytes [`arm_interrupt_leave`] armed.
pub fn disarm_interrupt_leave() {
    handler::disarm_interrupt_leave();
}

/// Say that the client handles SIGINT, SIGTERM and SIGHUP from now on. Until
/// then [`enable_terminal_escape_restore`] has them restore the terminal.
pub fn ending_signals_are_handled() {
    handler::ending_signals_are_handled();
}

/// Downgrade the SIGSEGV/SIGBUS/SIGABRT handlers to termios-only restoration.
/// Call when TUI modes are disabled.
pub fn disable_terminal_escape_restore() {
    handler::disable_terminal_escape_restore();
}
