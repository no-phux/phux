use super::words::session_position;
use super::*;
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};

#[test]
fn ergonomics_session_position_uses_visible_session_order() {
    let mut desk = crate::test_support::window();
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "work"),
            SessionInfo::new(SessionId::new(2), "quick"),
        ]);
    desk.connection.topology = Some(phux_client_runtime::control::Topology::from_snapshot(
        &snapshot,
    ));
    assert_eq!(
        session_position(&desk, "work"),
        Some("session 1 of 1".to_owned())
    );
    assert_eq!(session_position(&desk, "quick"), None);
}

fn phone() -> rune::Runtime<Desk> {
    let mut desk = crate::test_support::settings_window().with_phone(true);
    desk.settings_open = false;
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (393.0, 852.0),
        rune::Env::new(false, 1.0),
    );
    for frame in 0..3 {
        rt.frame(f64::from(frame));
    }
    rt
}

/// The keys of the place's lines on screen.
fn place_lines(rt: &rune::Runtime<Desk>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.key)
        .filter(|k| k.starts_with("phone-place-"))
        .collect()
}

/// Before any session exists the bar says nothing about one: no stand-in
/// session called "phux", and the place opens Connections, not a
/// switcher with nothing to switch between.
#[test]
fn with_no_session_the_bar_invents_none() {
    let rt = phone();
    assert!(rt.state.selected_session_name().is_none());
    let lines = place_lines(&rt);
    assert!(!lines.is_empty(), "the place has a title");
    assert!(
        lines.iter().all(|k| !k.contains("phux")),
        "no session named for it: {lines:?}"
    );
    let place = crate::ui::element(&rt, "phone-place");
    assert_eq!(place.label.as_deref(), Some("Connections"));
}

#[test]
fn an_untitled_native_terminal_keeps_the_computer_and_progress_on_separate_lines() {
    let (_client, mut rt) = crate::test_support::input_fixture_showing("❯ ");
    rt.set_viewport((320.0, 340.0), 2.0);
    rt.update(|d, tx| {
        d.phone = Some(crate::desk::phone::Phone::default());
        d.native = Some(crate::mobile::Platform::test());
        d.set_accessibility(true, "UICTContentSizeCategoryAccessibilityXXXL");
        tx.instant();
    });
    crate::test_support::drive::settle_ticks(&mut rt);
    let lines = place_lines(&rt);
    let machine = rt.state.machines.label();
    assert!(
        lines.contains(&format!("phone-place-title-{machine}")),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"phone-place-detail-Connecting…".to_owned()),
        "{lines:?}"
    );
}
