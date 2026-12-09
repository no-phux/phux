//! A checked box reads as checked in every state: under the pointer it
//! keeps its accent fill, and disabled its tick still carries the accent.

use rune::Color;
use rune_kit::{Checkbox, State};

use super::super::{Inputs, Paint, Tokens};

fn tokens(dark: bool) -> std::rc::Rc<Tokens> {
    Tokens::resolve(&Inputs::system(dark))
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "a runtime view takes its state by reference"
)]
fn hovered_box(_: &(), cx: &mut rune::Cx<()>) -> rune::El {
    let t = tokens(cx.system_dark());
    Checkbox::new(true)
        .label("Checked")
        .state(State::Hover)
        .build(t.controls(false))
}

fn near(a: Color, b: Color, by: f32) -> bool {
    (a.r - b.r).abs() < by && (a.g - b.g).abs() < by && (a.b - b.b).abs() < by
}

#[test]
fn a_checked_box_keeps_its_fill_under_the_pointer() {
    for dark in [true, false] {
        let t = tokens(dark);
        let mut rt =
            crate::test_support::runtime((), hovered_box, (200.0, 60.0), rune::Env::new(dark, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let control = (rt.elements().into_iter())
            .find(|e| e.key.as_deref() == Some("control"))
            .expect("the box");
        let accent = t.roles.accent.accent.paint();
        let hover = t.controls(false).c.surface_hover;
        assert!(
            near(control.fill, accent, 0.12),
            "dark {dark}: {:?} is the accent, washed",
            control.fill
        );
        assert!(!near(control.fill, hover, 1e-3), "not the unchecked hover");
    }
}

#[test]
fn a_disabled_checked_box_ticks_in_the_accent() {
    for dark in [true, false] {
        let t = tokens(dark);
        let disabled = &t.controls(true).c;
        let accent = t.roles.accent.accent.paint();
        assert!(near(disabled.std_icon, accent, 1e-3), "the accent's hue");
        assert!(
            disabled.std_icon.a < accent.a && disabled.std_icon.a > 0.0,
            "at a disabled strength"
        );
        assert_eq!(
            t.controls(false).metrics.checkbox.map(|c| c.fill),
            Some(accent),
            "the kit's own checked colours"
        );
    }
}
