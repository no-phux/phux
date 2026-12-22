use super::*;

use crate::test_support::window as desk;

fn texts(desk: &Desk) -> Vec<&str> {
    let entries = desk.toasts().entries().iter();
    entries.map(|e| e.options.text.as_str()).collect()
}

fn tick(desk: &mut Desk, clock: f64) -> bool {
    desk.clock = clock;
    desk.expire_notice(&mut Tx::default())
}

#[test]
fn a_note_toasts_naming_its_pane_and_an_error_reads_as_one() {
    let mut desk = desk();
    desk.settings.notifications = false;
    let note = Note {
        level: NoteLevel::Error,
        title: "build failed".to_owned(),
        body: Some("3 errors".to_owned()),
        at: 1,
        notify: false,
        id: None,
    };
    assert!(desk.note_posted(&ResourceId::local(3), &note));
    let notice = desk.notice.as_ref().expect("a toast");
    assert_eq!(notice.kind, NoticeKind::Error);
    assert!(
        notice.text.ends_with(": build failed — 3 errors"),
        "{}",
        notice.text
    );
}

#[test]
fn a_note_from_an_undescribed_pane_never_names_its_raw_id() {
    let mut desk = desk();
    desk.settings.notifications = false;
    let note = Note {
        level: NoteLevel::Info,
        title: "Build finished".to_owned(),
        body: None,
        at: 1,
        notify: false,
        id: None,
    };
    assert!(desk.note_posted(&ResourceId::local(9), &note));
    let notice = desk.notice.as_ref().expect("a toast");
    assert_eq!(notice.text, "Pane: Build finished");
}

fn note(level: NoteLevel, notify: bool) -> Note {
    Note {
        level,
        title: "build failed".to_owned(),
        body: None,
        at: 1,
        notify,
        id: None,
    }
}

#[test]
fn only_the_main_window_posts_a_notes_system_notification() {
    let pane = ResourceId::local(3);
    let mut main = desk();
    main.settings.notifications = true;
    main.focused = false;
    let (error, info) = (note(NoteLevel::Error, false), note(NoteLevel::Info, false));
    assert!(main.posts_note(&pane, &error), "out of sight");
    assert!(!main.posts_note(&pane, &info), "info only toasts");
    let mut extra = desk();
    extra.settings.notifications = true;
    extra.focused = false;
    extra.machines.extra = Some("window-2".to_owned());
    assert!(!extra.posts_note(&pane, &error), "no second post");
    assert!(extra.note_posted(&pane, &error), "it still toasts");
    assert!(extra.notice.is_some());
}

#[test]
fn a_programs_osc_notification_posts_out_of_sight_but_not_in_front() {
    let pane = ResourceId::local(3);
    let osc = note(NoteLevel::Info, true);
    let mut desk = desk();
    desk.settings.notifications = true;
    desk.focused = false;
    assert!(desk.posts_note(&pane, &osc), "the window is behind");
    desk.focused = true;
    desk.connection.layout = Some(phux_client_core::layout::LayoutNode::Leaf(pane.clone()));
    assert!(!desk.posts_note(&pane, &osc), "you're looking at it");
    desk.settings_open = true;
    assert!(desk.posts_note(&pane, &osc), "settings cover the pane");
    desk.settings_open = false;
    desk.settings.alert_focused = true;
    assert!(desk.posts_note(&pane, &osc), "alert_focused alerts in view");
    desk.inbox.muted.insert(
        pane.clone(),
        phux_protocol::wire::frame::PaneNotify::UnreadOnly,
    );
    assert!(!desk.posts_note(&pane, &osc), "muted pane stays silent");
}

#[test]
fn toasts_stack_newest_in_front_and_each_keeps_its_own_time() {
    let mut desk = desk();
    desk.say(NoticeKind::Error, "Rename failed");
    desk.clock = 1.0;
    desk.say(NoticeKind::Info, "Copied");
    assert_eq!(texts(&desk), ["Rename failed", "Copied"]);
    assert_eq!(
        desk.notice.as_ref().map(|n| n.text.as_str()),
        Some("Copied")
    );
    assert!(tick(&mut desk, 7.0), "the info toast goes at 7");
    assert_eq!(texts(&desk), ["Rename failed"], "the error stays to 12");
    assert!(tick(&mut desk, 12.0));
    assert!(desk.toasts().is_empty());
}

#[test]
fn a_repeat_of_the_front_toast_stays_in_place_and_restarts_its_time() {
    let mut desk = desk();
    desk.say(NoticeKind::Info, "Copied");
    desk.clock = 4.0;
    desk.say(NoticeKind::Info, "Copied");
    assert_eq!(texts(&desk), ["Copied"], "not a second copy");
    assert_eq!(desk.toasts().next_due(), Some(10.0), "six from the repeat");
}

#[test]
fn an_offer_is_taken_from_its_own_toast_and_that_toast_goes() {
    fn opened(desk: &mut Desk) {
        desk.settings_open = true;
    }
    let mut desk = desk();
    desk.offer("New here?", "Show me", opened);
    let id = desk.toasts().front().map(|e| e.id).expect("a tip");
    desk.say(NoticeKind::Info, "Copied");
    desk.take_offer_of(id);
    assert!(desk.settings_open, "the tip's action ran");
    assert_eq!(texts(&desk), ["Copied"], "only the tip went");
}

#[test]
fn a_click_pins_the_stack_open_past_the_pointer_until_another() {
    let mut desk = desk();
    desk.say(NoticeKind::Error, "Rename failed");
    let tx = &mut Tx::default();
    desk.pin_toasts();
    assert!(desk.toasts().expanded() && desk.toasts().pinned());
    desk.toast_input(ToastInput::PointerLeft, tx);
    assert!(desk.toasts().expanded(), "the pin holds it open");
    assert!(!tick(&mut desk, 30.0), "and its time waits");
    desk.pin_toasts();
    assert!(!desk.toasts().expanded() && !desk.toasts().pinned());
    assert!(tick(&mut desk, 42.0), "its time runs again");
    desk.say(NoticeKind::Info, "Copied");
    assert!(!desk.toasts().pinned(), "nothing left, no pin");
}

#[test]
fn an_info_toast_waits_out_an_upload_then_goes() {
    let mut desk = desk();
    desk.connection
        .uploads
        .push(crate::desk::connection::Upload {
            transfer: 2,
            terminal: ResourceId::local(1),
            destination: None,
            origin_server: None,
        });
    desk.say(NoticeKind::Info, "Uploading image…");
    desk.say(NoticeKind::Error, "Rename failed");
    assert!(tick(&mut desk, 12.0), "the error's time is up");
    assert_eq!(texts(&desk), ["Uploading image…"], "uploading stays");
    assert!(!tick(&mut desk, 100.0));
    desk.connection.uploads.clear();
    assert!(tick(&mut desk, 100.1), "the upload is over");
    assert!(desk.toasts().is_empty());
}

#[test]
fn a_note_from_a_pane_out_of_sight_offers_to_show_it() {
    let (client, mut rt) = crate::test_support::input_fixture();
    rt.state.connection.topology = client.topology();
    let desk = &mut rt.state;
    desk.settings.notifications = false;
    let Some(terminal) = desk.connection.shown.as_ref().map(|s| s.resource.clone()) else {
        panic!("a pane is shown");
    };
    let note = Note {
        level: NoteLevel::Info,
        title: "tests passed".to_owned(),
        body: None,
        at: 1,
        notify: false,
        id: None,
    };
    desk.focused = true;
    desk.note_posted(&terminal, &note);
    let in_view = desk.notice.clone();
    assert_eq!(
        in_view.and_then(|n| n.target),
        None,
        "in view: nothing to show"
    );
    desk.clear_notices();
    desk.focused = false;
    desk.note_posted(&terminal, &note);
    let notice = desk.notice.clone();
    assert_eq!(
        notice.as_ref().and_then(|n| n.action).map(|(l, _)| l),
        Some("Show")
    );
    assert!(matches!(
        notice.and_then(|n| n.target),
        Some(Target::Terminal { id, .. }) if id == terminal
    ));
    let Some(id) = desk.toasts().front().map(|e| e.id) else {
        panic!("a toast");
    };
    desk.take_offer_of(id);
    assert!(desk.toasts().is_empty(), "Show takes the toast with it");
    assert_eq!(
        desk.toasts.taken, None,
        "nothing left over for the next offer"
    );
}
