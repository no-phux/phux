//! Local phone navigation answers immediately while the server withholds
//! the frames for a switch. A timed-out or superseded pick never delays a
//! newer intent or outlives the page that replaced it.

use super::*;
use crate::desk::phone::swipe::{GIVE_UP, PICK_HOLD};
use crate::test_support::drive::{poll_at, reveal};

fn tap_row(rt: &mut Runtime<Desk>, key: &str, at: f64) {
    let _ = reveal(rt, key);
    tap(rt, key, at);
}

#[test]
fn withheld_frames_leave_navigation_and_search_responsive() {
    let (client, mut rt) = detailed();
    rt.set_system_reduced_motion(true);
    poll_at(&mut rt, 1.0);
    let _ = client.take_outbound();

    tap(&mut rt, "phone-back", 0.1);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    tap_row(&mut rt, "phone-needs-you-pane-@4", 0.2);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.phone_picking(), Some(&ResourceId::local(4)));
    assert!(rt.state.switch_pending());

    // No frame for @4 is fed: local filtering answers on its own, retires
    // the delayed dismissal, and keeps the old grid shielded behind it.
    tap(&mut rt, "phone-session-query", 0.3);
    rt.key(crate::keys::plain(Key::Text("review".into())));
    settle_ticks(&mut rt);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "review");
    assert!(rt.find("phone-session-pane-@2").is_some());
    assert!(rt.find("phone-session-pane-@1").is_none());
    assert!(rt.state.phone_picking().is_none());
    assert!(rt.state.switch_covers());
    assert_eq!(rt.state.selection_target(), Some(&ResourceId::local(4)));
    assert_eq!(
        rt.state.phone_current_session().as_deref(),
        Some("api — authentication and permissions")
    );
    assert!(!rt.state.phone_touches(&ResourceId::local(1)));

    // Closing and opening Pane actions are local too. The old pick's
    // deadline must not close the page that replaced it.
    tap(&mut rt, "phone-navigation-close", 0.4);
    assert_eq!(rt.state.phone_page(), None);
    tap(&mut rt, "phone-more", 0.5);
    assert_eq!(rt.state.phone_page(), Some(Page::Actions));
    assert!(rt.find("phone-action-NewTerminal").is_some());
    poll_at(&mut rt, 1.0 + PICK_HOLD + 0.1);
    assert_eq!(rt.state.phone_page(), Some(Page::Actions));
    assert!(rt.state.switch_covers());
    assert!(!rt.state.phone_touches(&ResourceId::local(1)));
    no_terminal_input(&client);
}

#[test]
fn a_timed_out_pick_leaves_rapid_new_intent_and_old_terminal_inert() {
    let (client, mut rt) = detailed();
    rt.set_system_reduced_motion(true);
    poll_at(&mut rt, 2.0);
    let _ = client.take_outbound();

    tap(&mut rt, "phone-back", 0.1);
    tap_row(&mut rt, "phone-session-pane-@3", 0.2);
    assert_eq!(rt.state.phone_picking(), Some(&ResourceId::local(3)));

    poll_at(&mut rt, 2.0 + PICK_HOLD * 0.5);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.phone_picking(), Some(&ResourceId::local(3)));

    poll_at(&mut rt, 2.0 + PICK_HOLD + 0.01);
    assert_eq!(rt.state.phone_page(), None);
    assert_eq!(rt.state.phone_picking(), None);
    assert!(rt.state.switch_covers());
    assert_eq!(rt.state.selection_target(), Some(&ResourceId::local(3)));
    assert!(!rt.state.phone_touches(&ResourceId::local(1)));

    // The next tap and filter are answered at once while the server still
    // withholds the switch's frame.
    tap(&mut rt, "phone-back", 0.3);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    tap(&mut rt, "phone-session-query", 0.4);
    rt.key(crate::keys::plain(Key::Text("review".into())));
    settle_ticks(&mut rt);
    assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "review");
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert!(rt.find("phone-session-pane-@2").is_some());
    assert!(rt.find("phone-session-pane-@1").is_none());

    // The timed-out pick's deadline is behind us and never reaches the new
    // page; the cover still shields the old terminal.
    poll_at(&mut rt, 2.0 + PICK_HOLD + 0.1);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "review");
    assert!(rt.state.switch_covers());
    assert!(!rt.state.phone_touches(&ResourceId::local(1)));

    // When the switch gives up, the old terminal returns, but the newer
    // page and filter remain in place.
    poll_at(&mut rt, 2.0 + PICK_HOLD + GIVE_UP + 0.01);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "review");
    assert!(!rt.state.switch_covers());
    assert!(rt.state.phone_touches(&ResourceId::local(1)));
    no_terminal_input(&client);
}

#[test]
fn a_superseded_pick_keeps_the_page_and_new_intent_owns_its_deadline() {
    let (client, mut rt) = detailed();
    rt.set_system_reduced_motion(true);
    poll_at(&mut rt, 3.0);
    let _ = client.take_outbound();

    tap(&mut rt, "phone-back", 0.1);
    tap_row(&mut rt, "phone-session-pane-@3", 0.2);
    assert_eq!(rt.state.phone_picking(), Some(&ResourceId::local(3)));

    poll_at(&mut rt, 3.0 + PICK_HOLD * 0.4);
    assert_eq!(rt.state.phone_picking(), Some(&ResourceId::local(3)));

    // A second pick arrives before the first's hold expires.
    tap_row(&mut rt, "phone-needs-you-pane-@4", 0.3);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.phone_picking(), Some(&ResourceId::local(4)));
    assert_eq!(rt.state.selection_target(), Some(&ResourceId::local(4)));

    // Past the first pick's deadline but inside the second's own hold:
    // the page stays up and names the second pane.
    poll_at(&mut rt, 3.1 + PICK_HOLD * 0.75);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.phone_picking(), Some(&ResourceId::local(4)));
    assert_eq!(rt.state.selection_target(), Some(&ResourceId::local(4)));
    assert!(!rt.state.switch_covers());

    // Rapid new intent after the superseded pick: the filter answers now,
    // retires the pick's timer, and keeps shielding the old grid.
    tap(&mut rt, "phone-session-query", 0.4);
    rt.key(crate::keys::plain(Key::Text("editor".into())));
    settle_ticks(&mut rt);
    assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "editor");
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert!(rt.find("phone-session-pane-@1").is_some());
    assert!(rt.state.phone_picking().is_none());
    assert!(rt.state.switch_covers());
    assert_eq!(rt.state.selection_target(), Some(&ResourceId::local(4)));
    assert_eq!(
        rt.state.phone_current_session().as_deref(),
        Some("api — authentication and permissions")
    );
    assert!(!rt.state.phone_touches(&ResourceId::local(1)));

    // Neither pick's old deadline reaches the newer search or page.
    poll_at(&mut rt, 3.1 + PICK_HOLD + 0.1);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "editor");
    assert!(rt.state.switch_covers());
    assert!(!rt.state.phone_touches(&ResourceId::local(1)));
    no_terminal_input(&client);
}
