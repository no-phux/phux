use super::*;

fn hosts(names: &[&str]) -> Vec<(String, bool)> {
    names.iter().map(|n| ((*n).to_owned(), true)).collect()
}

#[test]
fn the_first_layout_opens_at_the_themes_time_of_day() {
    let mut stage = Stage {
        nt_target: 1.0,
        ..Stage::default()
    };
    assert_eq!(
        stage.relayout([800.0, 600.0], &hosts(&["a"]), 0),
        Some([0.0, 0.0])
    );
    assert_eq!(stage.nt, 1.0, "no fade in from day");
    assert_eq!(stage.generation, 1);
    // A later change of theme eases.
    stage.nt_target = 0.0;
    stage.relayout([900.0, 600.0], &hosts(&["a"]), 0);
    assert_eq!(stage.nt, 1.0);
}

#[test]
fn a_layout_is_taken_once_per_size_machines_and_roster() {
    let mut stage = Stage::default();
    let two = hosts(&["a", "b"]);
    assert!(
        stage.relayout([0.0, 600.0], &two, 0).is_none(),
        "no size yet"
    );
    assert!(
        stage.relayout([800.0, 600.0], &[], 0).is_none(),
        "no machines"
    );
    assert!(stage.relayout([800.0, 600.0], &two, 0).is_some());
    assert!(stage.relayout([800.0, 600.0], &two, 0).is_none());
    assert_eq!(
        stage.relayout([800.0, 600.0], &two, 7),
        Some([800.0, 600.0])
    );
    assert_eq!(stage.generation, 2);
}

#[test]
fn night_eases_to_the_theme_and_lands_on_it() {
    let mut stage = Stage {
        nt_target: 1.0,
        ..Stage::default()
    };
    stage.tick(STEP);
    assert!(stage.nt > 0.0 && stage.nt < 0.1, "{}", stage.nt);
    for _ in 0..600 {
        stage.tick(STEP);
    }
    assert_eq!(stage.nt, 1.0, "settled exactly, so day paints alone");
}

#[test]
fn frames_become_whole_fixed_steps() {
    let mut stage = Stage::default();
    assert_eq!(stage.steps(STEP * 2.5).0, 2);
    assert_eq!(stage.steps(STEP * 0.6).0, 1, "the carry adds up");
    let mut stalled = Stage::default();
    let (n, dt) = stalled.steps(1.0);
    assert!(n <= 3 && dt == MAX_FRAME, "a stall is capped: {n} {dt}");
    let mut still = Stage {
        reduce: true,
        ..Stage::default()
    };
    let (n, dt) = still.steps(MAX_FRAME);
    assert!(
        (dt - MAX_FRAME * REDUCED).abs() < 1e-6 && n == 1,
        "{n} {dt}"
    );
}

#[test]
fn a_machine_index_is_clamped_to_the_layout() {
    let mut stage = Stage::default();
    assert_eq!(stage.host_name(3), "");
    stage.relayout([800.0, 600.0], &hosts(&["a", "b"]), 0);
    assert_eq!(stage.host_name(1), "b");
    assert_eq!(stage.host_name(9), "b");
}

#[test]
fn the_camera_follows_a_pick_inside_the_scene() {
    let mut stage = Stage::default();
    stage.relayout([1000.0, 600.0], &hosts(&["a"]), 0);
    assert_eq!(
        FollowCam::target(&stage, None),
        FollowCam::whole(1000.0, 600.0)
    );
    let corner = FollowCam::target(&stage, Some([0.0, 0.0]));
    assert_eq!(corner.z, 1.85);
    let (z, o) = corner.view(1000.0, 600.0);
    assert!(o[0] <= 0.0 && o[1] <= 0.0 && z > 1.0, "kept inside: {o:?}");
    stage.reduce = true;
    let mut cam = FollowCam::whole(1000.0, 600.0);
    cam.follow(&stage, Some([500.0, 300.0]), 1.0);
    assert!((cam.z - 1.85).abs() < 1e-3, "snaps with reduced motion");
}

#[test]
fn a_rank_card_needs_published_work() {
    let mut who = Who {
        id: ResourceId::local(1),
        name: "claude".to_owned(),
        host: 0,
        mood: Mood::Working,
        species: &crate::playground::CLAUDE,
        tier: 9,
        work: None,
        number: 1,
    };
    assert_eq!(who.rank_card(), None);
    who.work = Some(Work {
        turns: 3,
        working_s: 0.0,
    });
    let card = who.rank_card().expect("a card");
    assert!(card.starts_with("Rank: Legend · Work: "), "{card}");
}
