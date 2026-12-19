use super::*;

use crate::test_support::window as desk;

#[test]
fn a_view_the_engine_forgot_is_asked_for_again() {
    let mut desk = desk();
    let client = std::sync::Arc::new(phux_client_runtime::Runtime::embedded(
        phux_client_runtime::control::ControlOptions::default(),
    ));
    desk.connection.client = Some(client.clone());
    let view = |raw| phux_client_runtime::ViewId::from_raw(raw).expect("nonzero");
    // Nothing is published for either view: both died with the replica.
    desk.connection.shown = Some(Shown {
        resource: ResourceId::local(1),
        view: Some(view(1)),
    });
    desk.connection
        .others
        .insert(ResourceId::local(2), Some(view(2)));
    assert!(desk.drop_dead_views(&client));
    assert!(desk.connection.shown.is_none());
    assert!(desk.connection.others.is_empty());
    assert_eq!(
        desk.connection.wanted.as_ref().map(|(t, _)| t),
        Some(&ResourceId::local(1))
    );
    assert!(!desk.drop_dead_views(&client), "nothing left to drop");
}

#[test]
fn a_terminal_opening_leaves_a_warning_up() {
    let mut desk = desk();
    let warning = "Paste may not have landed; look before pasting again.";
    desk.say(NoticeKind::Error, warning);
    desk.clear_passing_notice();
    assert_eq!(desk.notice.as_ref().map(|n| n.text.as_str()), Some(warning));
}

#[test]
fn a_terminal_opening_clears_what_was_in_passing() {
    let mut desk = desk();
    desk.say(NoticeKind::Info, "Diagnostics copied.");
    desk.clear_passing_notice();
    assert_eq!(desk.notice, None);
    desk.say(NoticeKind::Error, input::INPUT_PAUSED);
    desk.clear_passing_notice();
    assert_eq!(desk.notice, None);
}
