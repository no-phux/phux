//! A disabled row looks disabled: its title faint, its mark, lines and
//! selection dimmed, where before only its press went away.

use rune::{El, col, el};

use super::{ListRow, Rhythm};
use crate::ui::tokens::{Inputs, Paint, Tokens};

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "a runtime view takes its state by reference"
)]
fn rows(off: &bool, cx: &mut rune::Cx<bool>) -> El {
    let t = Tokens::resolve(&Inputs::system(cx.system_dark()));
    let row = |key: &str, selected: bool| {
        ListRow::new(key, "Title", Rhythm::List)
            .leading(el().key(format!("{key}-mark")).size(8.0, 8.0))
            .line(el().key(format!("{key}-line")).size(8.0, 8.0))
            .selected(selected)
            .disabled(*off)
            .build(&t)
    };
    col()
        .w_full()
        .child(row("plain", false))
        .child(row("picked", true))
}

fn shown(off: bool) -> rune::Runtime<bool> {
    let env = rune::Env::new(true, 1.0);
    let mut rt = crate::test_support::runtime(off, rows, (300.0, 200.0), env);
    rt.frame(0.0);
    rt.frame(1.0);
    rt
}

fn element(rt: &rune::Runtime<bool>, key: &str) -> rune::ElementInfo {
    (rt.elements().into_iter())
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no {key}"))
}

fn dimmed(rt: &rune::Runtime<bool>, key: &str) -> bool {
    element(rt, key).layer_opacity < 1.0
}

#[test]
fn a_disabled_row_dims_its_mark_lines_and_selection() {
    let t = Tokens::resolve(&Inputs::system(true));
    let on = shown(false);
    assert!(!dimmed(&on, "plain-mark") && !dimmed(&on, "plain-line"));
    let off = shown(true);
    for key in ["plain-mark", "plain-line", "picked-mark"] {
        assert!(dimmed(&off, key), "{key} dims");
    }
    let titles: Vec<_> = (off.elements().into_iter())
        .filter(|e| e.text.as_deref() == Some("Title"))
        .filter_map(|e| e.text_color)
        .collect();
    assert_eq!(titles.len(), 2);
    assert!(titles.iter().all(|c| *c == t.roles.text.faint.paint()));
    // The picked row's fill is a layer of its own, dimmed with it.
    let picked = element(&off, "picked");
    assert!(picked.fill.a == 0.0, "the row itself carries no full wash");
    let washes = (off.elements().into_iter())
        .filter(|e| e.fill.a > 0.0 && e.layer_opacity < 1.0)
        .count();
    assert!(washes >= 1, "a dimmed selection wash");
}
