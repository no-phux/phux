//! A session header's disclosure stands on the trailing column every
//! heading's does, + and ⋯ before it, and points the way its panes are:
//! open over a search's matches.
use super::*;
use crate::ui::element;

fn turn(rt: &Runtime<Desk>, id: u32) -> f32 {
    rt.presented_pose(&format!("phone-session-disclosure-mark-{id}"))
        .expect("the session's disclosure")
        .rotation()
}

fn centre_x(rect: [f32; 4]) -> f32 {
    rect[0] + rect[2] / 2.0
}

#[test]
fn session_disclosure_ends_the_row_and_opens_over_search_matches() {
    let (_, mut rt) = detailed_at((393, 852), 1.0);
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        d.open_phone_sessions();
        tx.instant();
    });
    settle_for_snapshot(&mut rt);
    let disclosure = element(&rt, "phone-session-disclosure-1").rect;
    let more = element(&rt, "phone-session-more-1").rect;
    // The trailing column's centre: the card's edge less its inset and
    // half the column, where Connections' and Quiet's chevrons stand.
    let margin = crate::ui::tokens::phone::page_margin();
    let space = phux_design::tokens::SPACE;
    let column = 393.0 - margin - space.s4 - space.s4 / 2.0;
    assert!(
        (centre_x(disclosure) - column).abs() < 0.5,
        "{disclosure:?}"
    );
    assert!(more[0] + more[2] <= disclosure[0] + 0.5, "⋯ before it");
    // Fold it, then search: every match shows, and the mark says so.
    tap(&mut rt, "phone-session-disclosure-1", 0.1);
    settle_for_snapshot(&mut rt);
    assert!(rt.find("phone-session-pane-@2").is_none(), "folded");
    assert!(turn(&rt, 1).abs() < 0.01, "folded points right");
    rt.update(|d, _| d.phone.as_mut().unwrap().query.replace_text("review"));
    rt.update(Desk::phone_search_edited);
    settle_for_snapshot(&mut rt);
    assert!(
        rt.find("phone-session-pane-@2").is_some(),
        "the match shows"
    );
    let open = std::f32::consts::FRAC_PI_2;
    assert!((turn(&rt, 1) - open).abs() < 0.01, "open over matches");
}
