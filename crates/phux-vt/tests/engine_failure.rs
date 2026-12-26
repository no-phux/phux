//! What a trap in the engine leaves behind. Only Blood's engine survives one, and fails on request.

#![allow(clippy::expect_used, clippy::print_stderr, reason = "tests")]

use libghostty_vt::{RenderState, Terminal};

const FAULT: &str = "PHUX_TEST_ENGINE_FAULT";
const NAME: &str = "a_render_state_outlives_a_trap_in_its_update";

/// A frame that grows frees its memory first, so a trap after that must not free it again.
#[test]
fn a_render_state_outlives_a_trap_in_its_update() {
    if option_env!("GHOSTTY_DIR").is_none() {
        eprintln!("skipped: libghostty does not fail on request");
        return;
    }
    if std::env::var_os(FAULT).is_none() {
        // The engine reads the switch from its own environment.
        let test = std::env::current_exe().expect("this test");
        let status = std::process::Command::new(test)
            .args(["--exact", NAME])
            .env(FAULT, "1")
            .status()
            .expect("run it again");
        assert!(status.success(), "{status}");
        return;
    }
    let mut state = RenderState::new().expect("state");
    let mut lost = Terminal::new(80, 24).expect("terminal");
    lost.vt_write("e\u{301}".as_bytes());
    state.update(&lost).expect("first frame");
    lost.vt_write(b"\x1b]7;fault render\x1b\\");
    lost.resize(100, 30, 8, 16).expect("resize");
    assert!(state.update(&lost).is_err(), "the trap is an error");
    assert!(lost.cols().is_err(), "the terminal is gone");
    let next = Terminal::new(90, 20).expect("terminal");
    for _ in 0..2 {
        let frame = state.update(&next).expect("the state goes on");
        assert_eq!(frame.cols().ok(), Some(90));
    }
}
