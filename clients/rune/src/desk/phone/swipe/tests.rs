//! The swipe's arithmetic: its rubber band, its speed and its commit.

use super::*;

#[test]
fn the_rubber_band_gives_less_the_farther_it_goes() {
    let w = 400.0;
    let near = rubber(40.0, w);
    let far = rubber(400.0, w);
    assert!(near > 0.0 && near < 40.0);
    assert!(far < 400.0 * 0.5);
    assert!(far - rubber(360.0, w) < near);
    assert_eq!(rubber(-40.0, w), -near);
}

#[test]
fn same_clock_moves_keep_the_latest_distance() {
    let mut across = Across::new(0.0);
    across.sample(-60.0, 0.016);
    across.sample(-240.0, 0.016);
    assert_eq!(across.dx, -240.0);
    assert!(across.commits(across.dx, 400.0, SESSION_COMMIT, 132.0, 0.3));
    across.sample(-40.0, 0.016);
    assert_eq!(across.dx, -40.0);
    assert!(!across.commits(across.dx, 400.0, SESSION_COMMIT, 132.0, 0.3));
}

/// The two-sample average this replaced, fed the same samples: it
/// weighs the last interval's jitter as heavily as everything before.
fn midpoint_estimate(samples: &[(f64, f32)]) -> f32 {
    let mut velocity = 0.0;
    for pair in samples.windows(2) {
        let ((t0, x0), (t1, x1)) = (pair[0], pair[1]);
        let now = (x1 - x0) / crate::num::narrow(t1 - t0);
        velocity = f32::midpoint(velocity, now);
    }
    velocity
}

#[test]
fn a_steady_drag_on_irregular_touch_times_reads_its_true_speed() {
    // 1200 pt/s, sampled 4 to 12 ms apart, as coalesced touches and a
    // busy frame deliver them, each on a whole point and half a point
    // of a fingertip's tremor either side.
    let gaps = [0.008, 0.004, 0.012, 0.006, 0.010, 0.004, 0.012, 0.005];
    let mut across = Across::new(0.0);
    let (mut t, mut samples) = (0.0, vec![(0.0, 0.0)]);
    for (k, gap) in gaps.iter().cycle().take(16).enumerate() {
        t += gap;
        let tremor = if k % 2 == 0 { 0.5 } else { -0.5 };
        let x = (crate::num::narrow(t) * -1200.0).round() + tremor;
        across.sample(x, t);
        samples.push((t, x));
    }
    let fitted = across.velocity(t);
    assert!((fitted + 1200.0).abs() < 1200.0 * 0.05, "{fitted}");
    let averaged = midpoint_estimate(&samples);
    assert!(
        (averaged + 1200.0).abs() >= 1200.0 * 0.05,
        "the old estimate reads the last jitter as speed: {averaged}"
    );
}

#[test]
fn a_reversal_updates_distance_and_a_rest_cannot_revive_a_flick() {
    let mut across = Across::new(0.0);
    across.sample(-40.0, 0.02);
    across.sample(-80.0, 0.04);
    assert!(across.velocity(0.04) < -1500.0);
    across.sample(200.0, 0.3);
    assert_eq!(across.dx, 200.0, "a reversal updates distance");
    assert_eq!(across.velocity(0.3), 0.0, "a lone sample throws nothing");
}

#[test]
fn an_entire_drag_at_the_initial_clock_has_distance_but_no_fabricated_flick() {
    let mut across = Across::new(1.0);
    across.sample(-20.0, 1.0);
    assert!(!across.commits(across.dx, 400.0, PAGE_COMMIT, FLICK_MIN, 1.0));
    across.sample(-240.0, 1.0);
    assert!(across.commits(across.dx, 400.0, SESSION_COMMIT, 132.0, 1.0));
    assert_eq!(across.velocity(1.0), 0.0);
}

#[test]
fn a_slow_drag_commits_past_its_fraction_and_a_flick_short_of_it() {
    let mut across = Across::new(0.0);
    across.sample(-140.0, 1.0);
    assert!(across.commits(-140.0, 400.0, PAGE_COMMIT, FLICK_MIN, 1.0));
    assert!(!across.commits(-100.0, 400.0, PAGE_COMMIT, FLICK_MIN, 2.0));
    let mut flick = Across::new(0.0);
    flick.sample(-30.0, 0.016);
    flick.sample(-60.0, 0.032);
    assert!(flick.commits(-60.0, 400.0, PAGE_COMMIT, FLICK_MIN, 0.04));
    assert!(
        !flick.commits(-60.0, 400.0, PAGE_COMMIT, FLICK_MIN, 0.5),
        "a rest throws nothing"
    );
    flick.sample(-60.0, 0.5);
    assert!(
        !flick.commits(-60.0, 400.0, PAGE_COMMIT, FLICK_MIN, 0.5),
        "nor the lift's last still step after it"
    );
    let mut back = Across::new(0.0);
    back.sample(-200.0, 0.5);
    back.sample(-170.0, 0.516);
    back.sample(-140.0, 0.532);
    assert!(
        !back.commits(-140.0, 400.0, PAGE_COMMIT, FLICK_MIN, 0.54),
        "a flick back cancels"
    );
}

#[test]
fn the_detent_ticks_once_on_the_way_in() {
    let (mut past, mut feedback) = (false, None);
    tick(&mut past, true, Feedback::Detent, &mut feedback);
    assert_eq!(feedback.take(), Some(Feedback::Detent));
    tick(&mut past, true, Feedback::Detent, &mut feedback);
    tick(&mut past, false, Feedback::Detent, &mut feedback);
    assert_eq!(feedback, None);
}
