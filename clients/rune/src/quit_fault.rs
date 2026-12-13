//! Closing the window on Linux must not end in a crash (phux-kw8z8.5).
//!
//! At our Rune pin (fd4e8ec) an orderly quit on Wayland always ends in
//! SIGSEGV: `run_configured` drops `Windows` after winit has closed
//! `wl_display`, and the session-lock wire's `SharedGlobals` then calls
//! `wl_proxy_destroy` on the freed display. Rune fixed it upstream in
//! ea50a8f32 (#6726) by holding winit's display handle across that drop.
//!
//! By then every window's `Desk` has dropped: tabs, frame and plugin storage
//! are written, view leases released, and Rune has handed off the clipboard.
//! So once the last `Desk` drops during a quit, a segfault ends the process
//! with the clean exit it was making. Delete this module with the pin bump
//! past ea50a8f32.

use std::sync::atomic::{AtomicUsize, Ordering};

static LIVE: AtomicUsize = AtomicUsize::new(0);

/// One per `Desk`, the last field of its `Features`, which comes after
/// every field of `Desk` with teardown work: only plain values (the title,
/// scale, the phone and quick-terminal handles) drop after it.
#[derive(Debug)]
pub(crate) struct Live(());

impl Default for Live {
    fn default() -> Self {
        LIVE.fetch_add(1, Ordering::AcqRel);
        Self(())
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if LIVE.fetch_sub(1, Ordering::AcqRel) == 1 && rune::quitting() {
            end_on_fault();
        }
    }
}

/// From now on a segfault ends the process with exit code 0.
#[cfg(target_os = "linux")]
#[expect(unsafe_code, reason = "sigaction and _exit are libc calls")]
fn end_on_fault() {
    extern "C" fn exit(_: libc::c_int) {
        // SAFETY: `_exit` is async-signal-safe and runs nothing of ours.
        unsafe { libc::_exit(0) }
    }
    // SAFETY: the handler only calls `_exit`; the zeroed `sigaction` is a
    // valid empty mask with no flags.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = exit as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::sigaction(libc::SIGSEGV, &raw const action, std::ptr::null_mut());
    }
}

#[cfg(not(target_os = "linux"))]
const fn end_on_fault() {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    const CHILD: &str = "PHUX_TEST_RUNE_QUIT_FAULT_CHILD";

    /// Run in a child process: the handler is process-wide, and without it
    /// the segfault kills the process.
    #[test]
    fn a_segfault_after_the_last_window_quits_ends_the_process_cleanly() {
        if std::env::var_os(CHILD).is_some() {
            super::end_on_fault();
            #[expect(unsafe_code, reason = "raise is a libc call")]
            // SAFETY: raising a signal at ourselves; the handler never returns.
            unsafe {
                libc::raise(libc::SIGSEGV);
            }
            unreachable!("the handler ends the process");
        }
        let child = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "quit_fault::tests::a_segfault_after_the_last_window_quits_ends_the_process_cleanly",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .output()
            .expect("child test");
        assert_eq!(child.status.code(), Some(0), "{child:?}");
    }
}
