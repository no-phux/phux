//! Fatal-signal handler that restores the terminal and re-raises.
//!
//! MODIFIED FROM UPSTREAM (`xai-crash-handler`): only the terminal-restore
//! handlers are kept. See the Cargo.toml header.
//!
//! Everything reachable from a handler is async-signal-safe: raw `write(2)`,
//! `tcsetattr(3)`, `sigaction(2)`, and `raise(3)` over statics initialised
//! before the handler is registered. No allocation, no locks.

#[cfg(unix)]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};

    use crate::terminal;

    /// Saved original terminal state for restoration in the signal handler.
    // SAFETY: `termios` is a plain C struct of integers and arrays, for which
    // all-zero bytes is a valid value.
    static mut ORIGINAL_TERMIOS: libc::termios = unsafe { std::mem::zeroed() };

    /// Whether we successfully saved the original termios.
    static mut HAS_TERMIOS: bool = false;

    /// Alternate signal stack memory (16 KiB via mmap).
    const ALT_STACK_SIZE: usize = 16 * 1024;

    /// Guards against allocating the alternate signal stack more than once
    /// when [`install_terminal_restore_only`] runs on every attach.
    static ALT_STACK_INSTALLED: AtomicBool = AtomicBool::new(false);

    /// Save the current terminal state for restoration in signal handlers.
    fn save_termios() {
        // SAFETY: runs on the attaching thread before the handler reads these
        // statics (the handler is registered after this returns), and
        // `tcgetattr` only writes into the `termios` we pass it.
        unsafe {
            let termios = &mut *std::ptr::addr_of_mut!(ORIGINAL_TERMIOS);
            if libc::tcgetattr(0, termios) == 0 {
                *std::ptr::addr_of_mut!(HAS_TERMIOS) = true;
            }
        }
    }

    /// Allocate an alternate signal stack via mmap (survives stack overflow).
    ///
    /// No-op if already installed.
    fn setup_alt_stack() {
        if ALT_STACK_INSTALLED.swap(true, Ordering::AcqRel) {
            return;
        }
        // SAFETY: an anonymous private mapping has no aliasing preconditions,
        // and `sigaltstack` is given a fully initialised `stack_t` pointing at
        // that mapping only when `mmap` succeeded. The mapping is never
        // unmapped, so the stack outlives every handler invocation.
        unsafe {
            let stack_mem = libc::mmap(
                std::ptr::null_mut(),
                ALT_STACK_SIZE,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            );
            if stack_mem != libc::MAP_FAILED {
                let ss = libc::stack_t {
                    ss_sp: stack_mem,
                    ss_flags: 0,
                    ss_size: ALT_STACK_SIZE,
                };
                libc::sigaltstack(&ss, std::ptr::null_mut());
            }
        }
    }

    /// Restore termios and re-raise. No escape codes.
    ///
    /// # Safety
    ///
    /// Must only be called from a signal handler context.
    unsafe fn restore_termios_and_reraise(sig: libc::c_int) {
        // SAFETY: `tcsetattr`, `sigemptyset`, `sigaction`, and `raise` are all
        // async-signal-safe; the termios statics were written before the
        // handler was registered and are only read here.
        unsafe {
            if *std::ptr::addr_of!(HAS_TERMIOS) {
                libc::tcsetattr(0, libc::TCSANOW, std::ptr::addr_of!(ORIGINAL_TERMIOS));
            }
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = libc::SIG_DFL;
            sa.sa_flags = 0;
            libc::sigemptyset(&mut sa.sa_mask);
            libc::sigaction(sig, &sa, std::ptr::null_mut());
            libc::raise(sig);
        }
    }

    /// Restore terminal escape codes + termios, then re-raise.
    ///
    /// # Safety
    ///
    /// Must only be called from a signal handler context.
    unsafe fn restore_terminal_and_reraise(sig: libc::c_int) {
        terminal::restore_in_signal_handler();
        // SAFETY: forwarded from this function's own contract.
        unsafe { restore_termios_and_reraise(sig) };
    }

    /// Register a signal handler for SIGBUS, SIGSEGV, and SIGABRT.
    ///
    /// Flags: `SA_SIGINFO | SA_ONSTACK | SA_RESETHAND`. `SA_RESETHAND`
    /// resets disposition to `SIG_DFL` after delivery, preventing recursive
    /// faults in the handler from looping. The handlers additionally restore
    /// `SIG_DFL` and re-raise explicitly, so the process still terminates
    /// with the original signal's semantics (exit status, core dumps).
    ///
    /// # Safety
    ///
    /// `handler` must be a valid `sa_sigaction`-compatible function pointer.
    unsafe fn register_crash_signals(
        handler: unsafe extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void),
    ) {
        // SAFETY: `sa` is zero-initialised (a valid `sigaction`) and then
        // fully populated; the caller guarantees `handler` has the
        // `SA_SIGINFO` signature.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = handler as *const () as usize;
            sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESETHAND;
            libc::sigemptyset(&mut sa.sa_mask);

            libc::sigaction(libc::SIGBUS, &sa, std::ptr::null_mut());
            libc::sigaction(libc::SIGSEGV, &sa, std::ptr::null_mut());
            libc::sigaction(libc::SIGABRT, &sa, std::ptr::null_mut());
        }
    }

    /// Minimal handler: restore termios only (no escape codes), then re-raise.
    unsafe extern "C" fn terminal_restore_handler_basic(
        sig: libc::c_int,
        _info: *mut libc::siginfo_t,
        _ctx: *mut libc::c_void,
    ) {
        // SAFETY: only ever invoked by the kernel as a signal handler.
        unsafe { restore_termios_and_reraise(sig) };
    }

    /// Minimal handler: restore escape codes + termios, then re-raise.
    unsafe extern "C" fn terminal_restore_handler(
        sig: libc::c_int,
        _info: *mut libc::siginfo_t,
        _ctx: *mut libc::c_void,
    ) {
        // SAFETY: only ever invoked by the kernel as a signal handler.
        unsafe { restore_terminal_and_reraise(sig) };
    }

    /// The bytes [`arm_interrupt_leave`] writes to stdout on SIGINT, SIGTERM,
    /// or SIGHUP, and whether they are still owed.
    static LEAVE_PTR: std::sync::atomic::AtomicPtr<u8> =
        std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
    static LEAVE_LEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static LEAVE_ARMED: AtomicBool = AtomicBool::new(false);

    /// Write the armed leave bytes once, then die by `sig` as the default
    /// action would.
    unsafe extern "C" fn interrupt_leave_handler(
        sig: libc::c_int,
        _info: *mut libc::siginfo_t,
        _ctx: *mut libc::c_void,
    ) {
        if LEAVE_ARMED.swap(false, Ordering::AcqRel) {
            let ptr = LEAVE_PTR.load(Ordering::Acquire);
            let len = LEAVE_LEN.load(Ordering::Acquire);
            // SAFETY: `write(2)` is async-signal-safe; `ptr`/`len` describe
            // the `'static` slice stored before the handler was registered.
            unsafe {
                libc::write(1, ptr.cast::<libc::c_void>(), len);
            }
        }
        // SAFETY: `sigaction` and `raise` are async-signal-safe; resetting to
        // `SIG_DFL` first makes the re-raise take the default action.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = libc::SIG_DFL;
            libc::sigemptyset(&mut sa.sa_mask);
            libc::sigaction(sig, &sa, std::ptr::null_mut());
            libc::raise(sig);
        }
    }

    /// Write `leave` to stdout if SIGINT, SIGTERM, or SIGHUP kills the
    /// process before [`disarm_interrupt_leave`]. Later handlers (tokio's
    /// signal arms) replace these, which is what disarming wants anyway.
    pub fn arm_interrupt_leave(leave: &'static [u8]) {
        LEAVE_PTR.store(leave.as_ptr().cast_mut(), Ordering::Release);
        LEAVE_LEN.store(leave.len(), Ordering::Release);
        LEAVE_ARMED.store(true, Ordering::Release);
        // SAFETY: `sa` is zero-initialised and fully populated, and
        // `interrupt_leave_handler` has the SA_SIGINFO signature.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = interrupt_leave_handler as *const () as usize;
            sa.sa_flags = libc::SA_SIGINFO;
            libc::sigemptyset(&mut sa.sa_mask);
            for sig in ENDING {
                libc::sigaction(sig, &sa, std::ptr::null_mut());
            }
        }
    }

    /// Stop owing the leave bytes. The handlers stay installed until
    /// something replaces them, and act as the default action meanwhile.
    pub fn disarm_interrupt_leave() {
        LEAVE_ARMED.store(false, Ordering::Release);
    }

    /// Install a minimal SIGSEGV/SIGBUS/SIGABRT handler that restores termios
    /// on crash.
    ///
    /// Does NOT write terminal escape codes — call
    /// [`enable_terminal_escape_restore`] after TUI modes are enabled.
    pub fn install_terminal_restore_only() {
        save_termios();
        setup_alt_stack();
        // SAFETY: `terminal_restore_handler_basic` has the SA_SIGINFO signature.
        unsafe { register_crash_signals(terminal_restore_handler_basic) };
    }

    /// The signals that ask a process to end.
    const ENDING: [libc::c_int; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

    /// Whether [`ending_handler`] ends the process.
    static ENDING_IS_OURS: AtomicBool = AtomicBool::new(false);

    /// Restore the terminal and die by `sig`, before anything was painted.
    unsafe extern "C" fn ending_handler(
        sig: libc::c_int,
        _info: *mut libc::siginfo_t,
        _ctx: *mut libc::c_void,
    ) {
        if ENDING_IS_OURS.load(Ordering::Acquire) {
            terminal::restore_unpainted_in_signal_handler();
            // SAFETY: only ever invoked by the kernel as a signal handler.
            unsafe { restore_termios_and_reraise(sig) };
        }
    }

    /// Set what `sig` does to `then`, where it does one of `now`. Answers
    /// whether it did.
    fn replace_action(sig: libc::c_int, now: &[usize], then: usize) -> bool {
        // SAFETY: both structs are valid when zeroed, and `then` is `SIG_DFL`
        // or a handler with the SA_SIGINFO signature.
        unsafe {
            let mut current: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(sig, std::ptr::null(), &mut current) != 0
                || !now.contains(&current.sa_sigaction)
            {
                return false;
            }
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = then;
            if then != libc::SIG_DFL {
                sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
            }
            libc::sigemptyset(&mut sa.sa_mask);
            libc::sigaction(sig, &sa, std::ptr::null_mut()) == 0
        }
    }

    /// Upgrade SIGSEGV/SIGBUS/SIGABRT handlers to include terminal escape
    /// code restoration. Call when TUI modes are enabled.
    ///
    /// SIGINT, SIGTERM and SIGHUP restore the terminal too, until
    /// [`ending_signals_are_handled`]: the client has no handlers of its own
    /// before it is attached. One that is ignored or handled already stays so.
    pub fn enable_terminal_escape_restore() {
        terminal::find_terminal();
        // SAFETY: `terminal_restore_handler` has the SA_SIGINFO signature.
        unsafe { register_crash_signals(terminal_restore_handler) };
        let unhandled = [libc::SIG_DFL, interrupt_leave_handler as *const () as usize];
        for sig in ENDING {
            if replace_action(sig, &unhandled, ending_handler as *const () as usize) {
                ENDING_IS_OURS.store(true, Ordering::Release);
            }
        }
    }

    /// From here on the client's own handlers end it. Tokio's call the ones
    /// they replaced as well, so those must do nothing from now on.
    pub fn ending_signals_are_handled() {
        ENDING_IS_OURS.store(false, Ordering::Release);
    }

    /// Downgrade SIGSEGV/SIGBUS/SIGABRT handlers to termios-only restoration.
    /// Call when TUI modes are disabled.
    pub fn disable_terminal_escape_restore() {
        // SAFETY: `terminal_restore_handler_basic` has the SA_SIGINFO signature.
        unsafe { register_crash_signals(terminal_restore_handler_basic) };
        for sig in ENDING {
            replace_action(sig, &[ending_handler as *const () as usize], libc::SIG_DFL);
        }
    }
}

#[cfg(unix)]
pub use imp::{
    arm_interrupt_leave, disable_terminal_escape_restore, disarm_interrupt_leave,
    enable_terminal_escape_restore, ending_signals_are_handled, install_terminal_restore_only,
};

#[cfg(not(unix))]
pub fn ending_signals_are_handled() {}

#[cfg(not(unix))]
pub fn arm_interrupt_leave(_leave: &'static [u8]) {}

#[cfg(not(unix))]
pub fn disarm_interrupt_leave() {}

#[cfg(not(unix))]
pub fn install_terminal_restore_only() {}

#[cfg(not(unix))]
pub fn enable_terminal_escape_restore() {}

#[cfg(not(unix))]
pub fn disable_terminal_escape_restore() {}

#[cfg(all(test, unix))]
mod tests {
    /// Query the current disposition of `sig`.
    fn current_action(sig: libc::c_int) -> libc::sigaction {
        // SAFETY: a null `act` makes `sigaction` a pure query into `sa`.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            assert_eq!(libc::sigaction(sig, std::ptr::null(), &mut sa), 0);
            sa
        }
    }

    #[test]
    fn install_terminal_restore_only_registers_handlers() {
        super::install_terminal_restore_only();
        // Note: SA_RESETHAND is set in our sigaction call but macOS XNU does
        // not round-trip it through the sigaction query. The flag IS honored
        // for delivery; the integration tests that assert the process dies
        // with the original signal rely on it.
        for (sig, name) in [
            (libc::SIGSEGV, "SIGSEGV"),
            (libc::SIGBUS, "SIGBUS"),
            (libc::SIGABRT, "SIGABRT"),
        ] {
            let sa = current_action(sig);
            assert_ne!(
                sa.sa_sigaction,
                libc::SIG_DFL,
                "{name} handler should not be SIG_DFL after install"
            );
            assert_ne!(
                sa.sa_flags & libc::SA_ONSTACK,
                0,
                "{name} handler must use alternate signal stack"
            );
        }
    }
}
