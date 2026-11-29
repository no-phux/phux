//! Read actual presented shadow stacks, not only the authored token vectors.
use super::*;

const TIERS: [Tier; 3] = [Tier::Raised, Tier::Floating, Tier::Overlay];

fn presented(element: rune::El) -> Vec<rune::Shadow> {
    let mut rt = crate::test_support::runtime(
        element.key("shadow-probe").size(80.0, 40.0),
        |element, _| element.clone(),
        (120.0, 80.0),
        rune::Env::new(true, 2.0),
    );
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    rt.presented_pose("shadow-probe")
        .unwrap()
        .shadows()
        .to_vec()
}

#[test]
fn own_and_kit_present_css_stacks_back_to_front() {
    for dark in [false, true] {
        let t = system(dark);
        for tier in TIERS {
            let stored = t.tiers.of(tier);
            let expected: Vec<_> = stored.iter().rev().copied().collect();
            let kit = t
                .kit
                .shadow_layers(stored)
                .fold(rune::el(), rune::El::box_shadow);
            assert_eq!(presented(kit), expected, "Kit {dark}/{tier:?}");
            assert_eq!(
                presented(t.elevate(rune::el(), tier)),
                expected,
                "OWN {dark}/{tier:?}"
            );
        }
    }
}

#[test]
fn forced_colors_drop_shadows_from_every_tier() {
    for dark in [false, true] {
        let t = Tokens::resolve(&Inputs {
            forced: Some(forced::Forced::from(
                crate::test_support::visual::forced_colors(dark),
            )),
            ..Inputs::system(dark)
        });
        for tier in TIERS {
            assert!(presented(t.elevate(rune::el(), tier)).is_empty());
            assert!(presented(t.elevate_framed(rune::el(), tier)).is_empty());
            assert!(presented(t.elevate_outlined(rune::el(), tier)).is_empty());
        }
    }
}
