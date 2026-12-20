//! Where a phone question stands: above the terminal, never over it.

use super::{Scene, fixture, prepare, settle_layout};

/// Option A for phux-cf5ww.13: on a phone the question stands above the
/// terminal, which moves down and fits what is left, so the agent's own
/// prompt is never under the card.
#[test]
fn a_phone_question_stands_above_the_terminal_not_over_it() {
    let (_client, mut rt) = fixture((393, 852), true, 2.0);
    settle_layout(&mut rt);
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    let host = format!("{}{terminal}", crate::ui::questions::PANE_HOST);
    let alone = crate::ui::element(&rt, &host).rect;
    prepare(&mut rt, Scene::Inline, false);
    let [_, card_y, _, card_h] = crate::ui::element(&rt, &format!("ask-{terminal}")).rect;
    let [_, top, _, height] = crate::ui::element(&rt, &host).rect;
    assert!(
        card_y + card_h <= top,
        "the card ends at {} and the terminal starts at {top}",
        card_y + card_h
    );
    assert!(height < alone[3], "the terminal fits under the card");
    let rows = rt.state.metrics().cell_h * 8.0;
    assert!(
        height >= rows,
        "it keeps at least eight rows: {height} < {rows}"
    );
}
