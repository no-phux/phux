/// Types `bytes` and answers how long the loop waits before it takes them for
/// a key.
fn wait_after(state: &mut SessionLoop, bytes: &[u8]) -> Option<Duration> {
    state.parser.feed(bytes);
    state.esc_deadline = None;
    state.arm_esc_flush();
    state
        .esc_deadline
        .map(|at| at - tokio::time::Instant::now())
}

#[tokio::test(start_paused = true)]
async fn an_escape_waits_by_the_terminal_and_the_way_to_it() {
    let ms = |n| Some(Duration::from_millis(n));
    for (link, escape) in [(false, ms(10)), (true, ms(50))] {
        let mut rig = LoopRig::plain();
        rig.state.parser = StdinParser::new().over_link(link).asked_kitty();
        assert_eq!(wait_after(&mut rig.state, b"\x1b"), escape);
        // An Alt chord, or a function key of which the rest is on its way.
        assert_eq!(wait_after(&mut rig.state, b"O"), ms(100));
        assert_eq!(wait_after(&mut rig.state, b"P"), None, "F1 came whole");
        // The terminal has the protocol and phux's flags did not take.
        assert_eq!(wait_after(&mut rig.state, b"\x1b[?0u\x1b"), escape);
        rig.state.parser.flush();
        // They did: an Escape key is `CSI 27 u`, so this ESC begins something
        // or is a script's.
        assert_eq!(wait_after(&mut rig.state, b"\x1b[?5u\x1b"), ms(100));
        assert_eq!(wait_after(&mut rig.state, b"["), ms(100));
    }
}

/// The deadline stays where it was while other work wakes the loop.
#[tokio::test(start_paused = true)]
async fn an_escape_is_not_put_off_by_other_work() {
    let mut rig = LoopRig::plain();
    rig.state.parser = StdinParser::new();
    rig.state.parser.feed(b"\x1b");
    rig.state.arm_esc_flush();
    let due = rig.state.esc_deadline;
    tokio::time::advance(Duration::from_millis(7)).await;
    rig.state.arm_esc_flush();
    assert_eq!(rig.state.esc_deadline, due);
}
