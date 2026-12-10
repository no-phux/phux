//! A pane looking for its OpenCode server draws the timeline's ground and
//! says it is looking only once that takes long enough to notice.

use super::*;
use crate::test_support::drive::poll_at;
use crate::ui::delay::LIST_AFTER;
use crate::ui::seen;

#[test]
fn looking_is_quiet_until_it_takes_long_enough_to_notice() {
    let (_replica, mut rt) = window_on(endpoint_server(), "opencode", true, true);
    rt.update(|d, _| d.show(&agent(), "work"));
    let key = format!("opencode-{}-looking", agent());
    // The window's poll each frame, as it runs: the pane mounts on the first.
    let step = |rt: &mut Runtime<Desk>| {
        let clock = rt.clock + 1.0 / 60.0;
        poll_at(rt, clock);
    };
    step(&mut rt);
    for frame in 0..crate::num::sat_u32(((LIST_AFTER - 0.05) * 60.0).ceil()) {
        assert_eq!(
            seen(&rt, &key),
            Some(0.0),
            "the ground alone, frame {frame}"
        );
        step(&mut rt);
    }
    assert!(
        rt.find(&format!("opencode-{}", agent())).is_some(),
        "the ground"
    );
    for _ in 0..60 {
        step(&mut rt);
    }
    assert!(seen(&rt, &key).is_some_and(|o| o > 0.9), "then it says so");
    assert!(texts(&rt).contains("Looking for this session's OpenCode server."));
}
