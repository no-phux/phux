//! The switcher shows each session as its terminal looks, at once: the
//! live grid for the session on screen, the last picture of one seen
//! before, and only a slow first read of one never seen waits.

use super::*;
use crate::desk::phone::previews::Picture;

fn picture(rt: &Runtime<Desk>) -> Picture {
    rt.state.switcher_picture()
}

fn shown(rt: &Runtime<Desk>) -> Option<String> {
    match picture(rt) {
        Picture::Shown { preview, .. } => Some(preview.frame.row_text(0)),
        Picture::Waiting | Picture::Missing => None,
    }
}

/// The switcher open on the session on screen, then a step by its arrow
/// to the next, whose read is out.
fn opened_and_stepped() -> (std::sync::Arc<Client>, Runtime<Desk>, u32) {
    let (client, mut rt) = detailed();
    rt.set_system_reduced_motion(true);
    settle_ticks(&mut rt);
    let _ = client.take_outbound();
    tap(&mut rt, "phone-place", 0.1);
    assert!(
        matches!(picture(&rt), Picture::Shown { live: true, .. }),
        "the session on screen is its live grid, at once"
    );
    assert_eq!(reads(&client), []);
    tap(&mut rt, "phone-switcher-next", 0.3);
    let read = read_request(&client, 4);
    (client, rt, read)
}

#[test]
fn a_session_seen_before_shows_its_picture_at_once_and_refreshes_in_place() {
    let (client, mut rt, read) = opened_and_stepped();
    assert!(matches!(picture(&rt), Picture::Waiting));
    assert!(answer_read(&mut rt, &client, read, &["api ready"]));
    settle_ticks(&mut rt);
    assert_eq!(shown(&rt).as_deref(), Some("api ready"));
    let first = rt.state.switcher_picture();
    // Back to where you are: the live grid, no read.
    tap(&mut rt, "phone-switcher-prev", 0.6);
    assert!(matches!(picture(&rt), Picture::Shown { live: true, .. }));
    assert_eq!(reads(&client), []);
    // On again: the kept picture at once, never a loading state, while a
    // read refreshes it.
    tap(&mut rt, "phone-switcher-next", 0.9);
    assert_eq!(shown(&rt).as_deref(), Some("api ready"));
    assert!(rt.find("phone-switcher-loading").is_none());
    let again = read_request(&client, 4);
    // The same screen: the same picture, nothing to redraw.
    assert!(answer_read(&mut rt, &client, again, &["api ready"]));
    let (Picture::Shown { preview: was, .. }, Picture::Shown { preview: now, .. }) =
        (first, picture(&rt))
    else {
        panic!("a picture");
    };
    assert!(std::sync::Arc::ptr_eq(&was.frame, &now.frame));
    // A changed one replaces it.
    tap(&mut rt, "phone-switcher-prev", 1.2);
    tap(&mut rt, "phone-switcher-next", 1.5);
    let changed = read_request(&client, 4);
    assert!(answer_read(
        &mut rt,
        &client,
        changed,
        &["api: 3 tests failed"]
    ));
    assert_eq!(shown(&rt).as_deref(), Some("api: 3 tests failed"));
    no_terminal_input(&client);
}

#[test]
fn an_arrow_pages_the_card_in_from_the_side_its_session_lies_on() {
    let (_client, mut rt, _) = opened_and_stepped();
    let w = rt.state.phone.as_ref().unwrap().stage[0];
    assert!(w > 1.0);
    // Drawn beside the stage, on the right, to settle next poll.
    assert_eq!(card_shift(&rt), [w, 0.0]);
    rt.update(|d, tx| {
        d.settle_switcher(tx);
    });
    run_frames(&mut rt, 60);
    assert_eq!(card_shift(&rt), [0.0, 0.0]);
    // Back: in from the left.
    tap(&mut rt, "phone-switcher-prev", 2.0);
    assert_eq!(card_shift(&rt), [-w, 0.0]);
}

#[test]
fn a_failed_read_says_so_and_a_session_without_panes_never_waits() {
    let (client, mut rt, read) = opened_and_stepped();
    rt.update(|d, tx| {
        assert!(d.apply(
            &client,
            phux_client_runtime::control::Event::CommandResult {
                request_id: read,
                result: CommandResult::error(
                    phux_protocol::wire::frame::ErrorCode::InternalError,
                    "gone"
                ),
            },
            tx,
        ));
    });
    assert!(matches!(picture(&rt), Picture::Missing));
    // `notes` has no terminal to read.
    tap(&mut rt, "phone-switcher-next", 0.6);
    assert_eq!(reads(&client), []);
    assert!(matches!(picture(&rt), Picture::Missing));
    assert_eq!(switcher_page(&rt).caption, "No panes");
}

#[test]
fn choosing_a_session_keeps_both_pictures_for_the_way_between() {
    let (client, mut rt, read) = opened_and_stepped();
    assert!(answer_read(&mut rt, &client, read, &["api ready"]));
    let left = rt.state.selected_session_name().unwrap();
    // The paged card settles in, as the next poll lets it.
    rt.update(|d, tx| {
        d.settle_switcher(tx);
    });
    run_frames(&mut rt, 60);
    tap(&mut rt, "phone-switcher-card", 0.6);
    // Its terminal is on its way: the switcher stays up for it, on the
    // chosen session's picture, as a Sessions pick does.
    assert!(rt.state.phone_picking().is_some(), "held for its terminal");
    assert_eq!(shown(&rt).as_deref(), Some("api ready"));
    let topology = rt.state.connection.topology.clone().unwrap();
    let chosen = topology.session(2).unwrap();
    let preview = rt.state.cached_session_preview(chosen).expect("the chosen");
    assert_eq!(preview.frame.row_text(0), "api ready");
    let previous = topology.session_named(&left).unwrap();
    assert!(
        rt.state.cached_session_preview(previous).is_some(),
        "the session left, as it looked"
    );
}

/// However the phone leaves a session (a swipe, Sessions, the switcher),
/// the frame it last drew is kept for it; a move within it keeps nothing.
#[test]
fn leaving_a_session_keeps_its_last_frame() {
    let (_client, mut rt) = detailed();
    settle_ticks(&mut rt);
    let shown = rt.state.connection.shown.as_ref().expect("a terminal");
    let shown = crate::desk::Shown {
        resource: shown.resource.clone(),
        view: shown.view,
    };
    let topology = rt.state.connection.topology.clone().unwrap();
    let left = topology.session(1).unwrap();
    rt.update(|d, _| d.remember_leaving(&shown, &ResourceId::local(2)));
    assert!(
        rt.state.cached_session_preview(left).is_none(),
        "same session"
    );
    rt.update(|d, _| d.remember_leaving(&shown, &ResourceId::local(4)));
    let kept = rt.state.cached_session_preview(left).expect("kept");
    let live = rt.state.shown_frame().unwrap();
    assert!(std::sync::Arc::ptr_eq(&kept.frame, &live));
}

/// A phone's every resume moves the view epoch on: the switcher stays on
/// the session it previews, finds it again by key and reads it again, and
/// says the sessions changed only once that session is gone.
#[test]
fn a_reconnect_keeps_the_preview_or_offers_the_list_when_the_session_is_gone() {
    let (client, mut rt, read) = opened_and_stepped();
    assert!(answer_read(&mut rt, &client, read, &["api ready"]));
    let name = rt.state.switcher_selection().unwrap().0.name.clone();
    rt.update(|d, _| d.connection.view_epoch += 1);
    settle_ticks(&mut rt);
    assert_eq!(rt.state.switcher_selection().unwrap().0.name, name);
    assert!(rt.find("phone-switcher-card").is_some(), "no dead end");
    assert_eq!(shown(&rt).as_deref(), Some("api ready"));
    let mut rebuilt = false;
    rt.update(|d, tx| rebuilt = d.settle_switcher(tx));
    assert!(rebuilt);
    assert_eq!(previewed(&rt), 1);
    assert!(
        switcher_page(&rt).epoch_is(rt.state.connection.view_epoch),
        "caught up"
    );
    // The arrows page on the sessions as they are now.
    tap(&mut rt, "phone-switcher-prev", 0.9);
    assert_eq!(previewed(&rt), 0);
    tap(&mut rt, "phone-switcher-next", 1.2);
    // The session itself goes: offer a direct way back to the list.
    rt.update(|d, _| {
        let topology = d.connection.topology.as_mut().unwrap();
        topology.sessions.retain(|s| s.name != name);
        d.connection.view_epoch += 1;
    });
    settle_ticks(&mut rt);
    assert!(rt.state.switcher_selection().is_none());
    assert!(rt.find("phone-switcher-card").is_none());
    tap(&mut rt, "phone-switcher-browse", 1.5);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
}

/// A session left keeps its live frame, which holds a typed space as one;
/// read back on the way to it again, the same screen leaves the cell
/// empty. The kept picture stays: nothing crossfades into itself.
#[test]
fn a_session_left_and_read_back_unchanged_keeps_its_picture() {
    let (client, mut rt, read) = opened_and_stepped();
    let rows = ["$ cargo test", "test result: ok.  12 passed", "$ "];
    let session = rt.state.switcher_selection().unwrap().0.clone();
    let left = rt.state.read_screen(&rows, ResourceId::local(4));
    let left = crate::desk::phone::previews::typed_spaces(left);
    rt.update(|d, _| {
        let key = d.preview_key(&session);
        d.keep_preview(key, std::sync::Arc::clone(&left));
    });
    assert_eq!(shown(&rt).as_deref(), Some("$ cargo test"));
    assert!(answer_read(&mut rt, &client, read, &rows));
    let kept = rt.state.cached_session_preview(&session).expect("kept");
    assert!(std::sync::Arc::ptr_eq(&kept.frame, &left), "held still");
}

/// Right after a resume the connection is ahead of the view: no read can
/// go out yet. The card waits (its caption delayed) rather than saying
/// there is no preview, and reads once the view catches up.
#[test]
fn a_read_the_connection_cannot_send_yet_waits_instead_of_failing() {
    let (client, mut rt) = detailed();
    rt.set_system_reduced_motion(true);
    settle_ticks(&mut rt);
    let _ = client.take_outbound();
    // The view is behind the connection, as before a resume's topology.
    rt.update(|d, _| d.connection.view_epoch += 1);
    tap(&mut rt, "phone-place", 0.1);
    tap(&mut rt, "phone-switcher-next", 0.3);
    assert_eq!(reads(&client), [], "nothing sent on a stale view");
    assert!(matches!(picture(&rt), Picture::Waiting));
    assert!(rt.find("phone-switcher-missing").is_none());
    // The view catches up: the switcher reads it then.
    rt.update(|d, _| d.connection.view_epoch -= 1);
    settle_ticks(&mut rt);
    rt.update(|d, tx| {
        d.settle_switcher(tx);
    });
    let read = read_request(&client, 4);
    assert!(answer_read(&mut rt, &client, read, &["api ready"]));
    assert_eq!(shown(&rt).as_deref(), Some("api ready"));
}
