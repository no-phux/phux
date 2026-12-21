use super::*;

fn cut(phase: Phase) -> Cut {
    Cut {
        scene: ShaderSpec::new(BUILT_IN[0].1),
        phase,
        entering: true,
        seed: 0.0,
    }
}

#[test]
fn a_cut_covers_then_switches_then_waits_then_clears() {
    let covering = cut(Phase::Covering { since: 10.0 });
    assert!(matches!(step(&covering, false, 10.1), Step::Cover(by) if by > 0.0 && by < 1.0));
    assert!(matches!(step(&covering, false, 10.0 + COVER), Step::Switch));
    let held = cut(Phase::Held { since: 20.0 });
    assert!(matches!(step(&held, false, 20.5), Step::Wait));
    assert!(
        matches!(step(&held, true, 20.0), Step::Wait),
        "never a one-frame hold"
    );
    assert!(matches!(step(&held, true, 20.01 + HOLD_MIN), Step::Clear));
    assert!(
        matches!(step(&held, false, 20.0 + HOLD_MAX), Step::Clear),
        "a pane that never draws still shows"
    );
    let clearing = cut(Phase::Clearing { since: 30.0 });
    assert!(matches!(step(&clearing, true, 30.1), Step::Cover(by) if by > 0.0 && by < 1.0));
    assert!(matches!(step(&clearing, true, 30.0 + CLEAR), Step::Done));
}

#[test]
fn nothing_plays_under_reduced_motion_or_for_no_scene() {
    let mut scenes = Scenes::default();
    assert!(!scenes.cover(Some(NONE), true, 0.0));
    assert!(!scenes.cover(Some("no-such-scene"), true, 0.0));
    scenes.still.set(true);
    assert!(!scenes.cover(None, true, 0.0));
    assert!(!scenes.cutting());
    scenes.still.set(false);
    assert!(scenes.cover(None, true, 0.0));
    assert!(scenes.cutting());
}

#[test]
fn every_built_in_scene_is_found_and_named() {
    for (name, source) in BUILT_IN {
        assert!(find(name).is_some(), "{name}");
        assert!(source.contains("fn fs_main"), "{name}");
        // Covered must mean covered: the window changes under it.
        assert!(source.contains("rune_param(0u)"), "{name}");
    }
    assert_eq!(title("crt"), "CRT");
    assert_eq!(title("my-rain"), "My rain");
}
