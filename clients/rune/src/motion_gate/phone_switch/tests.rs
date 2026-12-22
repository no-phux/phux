//! What a switch on its way leaves on the phone, frame by frame, against
//! the same late server the gate's cells film.

use super::*;
use crate::desk::phone::swipe::{CUE, GIVE_UP, PICK_HOLD};

fn desk(s: &Switch) -> &Desk {
    &s.s.run.rt.state
}

fn page_next(s: &mut Switch) {
    let y = PHONE.1 * 0.5;
    s.stroke([320.0, y], [40.0, y + 6.0], 0.22);
}

fn covered(s: &Switch) -> Option<crate::desk::phone::swipe::Covered> {
    desk(s).phone.as_ref()?.swipe.switch.covered.clone()
}

/// Whether the top bar's second line names `session`.
fn subtitle_names(s: &Switch, session: &str) -> bool {
    let key = format!("phone-place-detail-{session}");
    s.s.run
        .rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.key)
        .any(|k| k.starts_with(&key))
}

fn asked() -> Vec<(f64, bool, ResourceId)> {
    SERVER.with(|server| {
        server
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |server| server.asked.clone())
    })
}

/// Paged to a session whose terminal is still on its way, the stage does
/// not call it landed: the old page stays parked, the session paged to
/// stands in its place, and the bar names it, not the terminal hidden
/// under it. Only its first frame lands it.
#[test]
fn a_paged_session_on_its_way_is_not_landed_until_its_first_frame() {
    let mut s = Switch::new(2.0);
    let before = desk(&s).page_key();
    page_next(&mut s);
    s.play(0.1);
    let d = desk(&s);
    assert!(d.switch_pending(), "the next session is asked for");
    assert_eq!(d.shown_resource(), Some(&ResourceId::local(1)));
    assert_eq!(d.page_key(), before, "the page is the terminal drawn");
    assert!(d.phone.as_ref().unwrap().swipe.leaving.is_some());
    let stand_in = covered(&s).expect("the session paged to stands in");
    assert_eq!(stand_in.name, "website");
    assert!(!stand_in.cue, "no cue for a moment");
    assert!(subtitle_names(&s, "website"), "the bar names the stand-in");
    assert!(!subtitle_names(&s, "budget"));
    s.play(CUE);
    assert!(covered(&s).expect("still on its way").cue);
    assert!(crate::ui::shows(&s.s.run.rt, "Opening…"));
    s.play(2.5);
    let d = desk(&s);
    assert_eq!(d.shown_resource(), Some(&ResourceId::local(2)));
    assert!(d.page_key().starts_with("website/"));
    assert!(covered(&s).is_none(), "the stand-in goes with the frame");
    assert!(subtitle_names(&s, "website"));
    s.done();
}

/// The phone's size for the terminal switched to goes to the server with
/// the attach, not a round trip later: its first frame comes at the size
/// it is drawn at.
#[test]
fn the_phone_size_goes_out_with_the_attach() {
    let mut s = Switch::new(0.25);
    page_next(&mut s);
    s.play(0.2);
    let two = ResourceId::local(2);
    let asked = asked();
    let attach = asked
        .iter()
        .find(|(_, attach, id)| *attach && *id == two)
        .map(|(at, ..)| *at)
        .expect("an attach");
    let resize = asked
        .iter()
        .find(|(_, attach, id)| !*attach && *id == two)
        .map(|(at, ..)| *at)
        .expect("a resize");
    assert!(
        (resize - attach).abs() < 1e-9,
        "the size went out at {resize}, the attach at {attach}"
    );
    s.play(1.0);
    s.done();
}

/// A Sessions row whose pane is on its way keeps Sessions up, the row
/// pressed, for a moment; then Sessions goes onto the session standing
/// in, never back onto the old terminal.
#[test]
fn a_picked_row_holds_sessions_then_leaves_onto_the_stand_in() {
    let mut s = Switch::new(2.0);
    s.tap("phone-back", 0.8);
    let two = ResourceId::local(2);
    let row = crate::ui::element_keys::phone_pane(&two, false);
    s.tap(&row, 0.0);
    assert_eq!(
        desk(&s).phone_picking(),
        Some(&two),
        "the row stays pressed"
    );
    assert!(s.s.run.rt.find(&row).is_some(), "Sessions stays up");
    assert!(covered(&s).is_none());
    s.play(PICK_HOLD + 0.05);
    let d = desk(&s);
    assert!(d.phone_picking().is_none());
    assert!(d.switch_pending());
    assert_eq!(covered(&s).expect("a stand-in").name, "website");
    s.play(2.5);
    assert!(covered(&s).is_none());
    s.done();
}

/// A pane that is there in time takes Sessions straight down onto it,
/// with no stand-in between.
#[test]
fn a_fast_pick_goes_straight_onto_its_pane() {
    let mut s = Switch::new(0.04);
    s.tap("phone-back", 0.8);
    let two = ResourceId::local(2);
    let row = crate::ui::element_keys::phone_pane(&two, false);
    s.tap(&row, 0.0);
    let mut stood_in = false;
    for _ in 0..30 {
        s.step();
        stood_in |= covered(&s).is_some();
    }
    assert!(!stood_in, "no stand-in for a pane there in time");
    assert_eq!(desk(&s).shown_resource(), Some(&two));
    assert!(desk(&s).phone_picking().is_none());
    s.play(1.0);
    s.done();
}

/// The page is the drawn terminal's, tab and all, while the session
/// paged to is already selected: the selected session's tabs are not the
/// drawn terminal's, and its active tab is not the page's.
#[test]
fn the_page_keeps_the_drawn_terminals_tab_while_the_next_is_selected() {
    let mut s = Switch::new(2.0);
    page_next(&mut s);
    s.play(0.1);
    let d = &mut s.s.run.rt.state;
    // The connection has selected the next session; the chrome still
    // names the drawn one (`Desk::displayed_session`).
    let selected = d
        .connection
        .client
        .as_ref()
        .and_then(|c| c.selected_session());
    assert_eq!(selected, Some(2), "website is selected");
    assert_eq!(d.selected_session_name().as_deref(), Some("budget"));
    let tab = |n: u8| crate::desk::Tab {
        id: [n; 16],
        name: n.to_string(),
        resources: vec![ResourceId::local(u32::from(n))],
        active: true,
        stacked: Vec::new(),
        locked: false,
    };
    d.connection.tabs.list = vec![tab(2)];
    d.connection.tabs.by_session.insert(1, vec![tab(1)]);
    d.connection.tabs.by_session.insert(2, vec![tab(2)]);
    let key = format!("budget/{}", crate::num::hex(&[1; 16]));
    assert_eq!(d.page_key(), key, "the drawn terminal's own tab");
    d.connection.tabs.by_session.clear();
    d.connection.tabs.list.clear();
    assert_eq!(d.page_key(), "budget/", "no tab rather than another's");
    d.connection.tabs.list = vec![tab(2)];
    assert_eq!(d.page_key(), "budget/", "not the selected session's");
    d.connection.tabs.list.clear();
    s.play(2.5);
    s.done();
}

/// Open in the switcher holds it up a moment for the session's terminal,
/// as a Sessions pick does, then leaves onto the session standing in,
/// never back onto the old terminal (`done` fails a frame that shows it).
#[test]
fn switcher_open_holds_then_leaves_onto_the_stand_in() {
    let mut s = Switch::new(2.0);
    s.tap("phone-place", 0.8);
    s.tap("phone-switcher-next", 0.6);
    s.tap("phone-switcher-open", 0.0);
    assert!(desk(&s).switch_pending());
    assert!(s.s.run.rt.find("phone-switcher-open").is_some(), "held up");
    assert!(covered(&s).is_none());
    s.play(PICK_HOLD + 0.05);
    assert!(desk(&s).phone_page().is_none());
    assert_eq!(covered(&s).expect("a stand-in").name, "website");
    assert!(subtitle_names(&s, "website"));
    s.play(2.5);
    assert!(covered(&s).is_none());
    s.done();
}

/// A switch the server takes and never streams does not stand in for
/// ever: after [`GIVE_UP`] the old terminal is back on the stage. Until
/// then the terminal hidden under the stand-in takes no touch or key: a
/// key waits for the terminal on its way (`Desk::hold_typed`), and goes
/// nowhere once the switch falls through. The old terminal back takes
/// the next.
#[test]
fn a_switch_never_answered_falls_through_and_keeps_input_off_the_hidden_terminal() {
    let mut s = Switch::new(0.04);
    SERVER.with(|server| {
        if let Some(server) = server.borrow_mut().as_mut() {
            server.delay = 600.0;
        }
    });
    page_next(&mut s);
    s.play(1.0);
    let one = ResourceId::local(1);
    assert!(covered(&s).is_some(), "standing in");
    assert!(!desk(&s).phone_touches(&one), "no touch reaches it");
    let key = |s: &mut Switch, text: &str| {
        let text = text.to_owned();
        s.act("a key", |rt| {
            rt.key(crate::keys::plain(rune::Key::Text(text)));
        });
    };
    key(&mut s, "x");
    s.play(GIVE_UP);
    let d = desk(&s);
    assert!(covered(&s).is_none(), "the switch fell through");
    assert!(d.phone.as_ref().unwrap().swipe.leaving.is_none());
    assert_eq!(d.shown_resource(), Some(&one));
    assert!(d.phone_touches(&one));
    s.play(0.6);
    let old = |e: &rune::ElementInfo| {
        e.text
            .as_deref()
            .is_some_and(|t| t.starts_with(SESSIONS[0]))
    };
    assert!(seen_on_stage(&s.s.run.rt, old), "the old terminal is back");
    assert_eq!(typed(), [], "the key never reached a pane");
    key(&mut s, "y");
    s.play(0.1);
    assert_eq!(typed(), [one], "the old terminal takes keys again");
    SERVER.with(|server| server.borrow_mut().take());
}

fn typed() -> Vec<ResourceId> {
    SERVER.with(|server| {
        server
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |server| server.typed.clone())
    })
}
