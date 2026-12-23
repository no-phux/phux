//! Settings' Animation set to Off holds a swipe still as the system's
//! Reduce Motion does, though the system asks for motion.
use super::*;
use phux_config_core::rune::MotionStyle;

/// Sessions open at once, under Off with the system's Reduce Motion off.
fn sessions_off() -> Runtime<Desk> {
    let (_, mut rt) = detailed();
    rt.set_system_reduced_motion(false);
    rt.update(|d, tx| {
        d.settings.motion = MotionStyle::Off;
        d.open_phone_sessions();
        tx.instant();
    });
    settle_ticks(&mut rt);
    rt
}

/// Let go short, the page is home in the next frame, not on a spring.
#[test]
fn under_off_a_short_swipe_lands_home_at_once() {
    let mut rt = sessions_off();
    drag(&mut rt, [300.0, 500.0], [-60.0, 0.0], 1.0);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(shift(&rt), [0.0, 0.0], "let go short, it comes home");
    assert_eq!(
        crate::ui::element(&rt, "phone-navigation-layer").rect[0],
        0.0,
        "home in the next frame"
    );
    assert!(!rt.animating, "nothing springs home under Off");
}

/// Past its point, the page is gone at once, frost and all.
#[test]
fn under_off_a_swipe_takes_the_page_at_once() {
    let mut rt = sessions_off();
    drag(&mut rt, [300.0, 500.0], [-200.0, 0.0], 1.0);
    assert_eq!(rt.state.phone_page(), None);
    assert!(
        rt.presented("phone-navigation-layer").is_none(),
        "the page is gone, not exiting under Off"
    );
    // Rune delivers queued layout callbacks on a follow-up frame.
    rt.frame(1.0 / 60.0);
    assert!(!rt.animating, "the page leaves without an exit under Off");
}
