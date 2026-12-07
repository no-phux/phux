//! The empty-search action is a field edit, never session creation.
use super::*;

const RECOVERY: &str = "phone-session-show-all";

fn reveal(rt: &mut Runtime<Desk>) {
    super::super::canvas::focus_by_tab(rt, RECOVERY);
    assert!(element(rt, RECOVERY).focused);
}

fn readable_label(rt: &Runtime<Desk>) {
    let action = element(rt, RECOVERY);
    let prefix = format!("{}/", action.path);
    let label = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&prefix) && e.text.as_deref() == Some("Show all sessions"))
        .unwrap();
    assert!(!label.text_cut && !label.truncate, "{label:?}");
    for axis in [0, 1] {
        assert!(
            label.rect[axis] >= action.rect[axis] - 0.5
                && label.rect[axis] + label.rect[axis + 2]
                    <= action.rect[axis] + action.rect[axis + 2] + 0.5,
            "label overflows its action: {label:?} within {action:?}"
        );
        assert!(
            label.visible[axis + 2] >= label.rect[axis + 2] - 0.5,
            "{label:?}"
        );
    }
}

fn recovered(client: &Client, rt: &Runtime<Desk>) {
    let phone = rt.state.phone.as_ref().unwrap();
    assert!(phone.query.text.is_empty() && phone.query.focused);
    assert!(element(rt, "phone-session-query").focused);
    assert!(rt.find(RECOVERY).is_none());
    assert!(rt.find("phone-session-empty").is_none());
    assert!(rt.find("phone-session-1").is_some());
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    no_terminal_input(client);
}

#[test]
fn empty_search_recovery_is_readable_reachable_and_keeps_the_selected_terminal() {
    for (size, native) in [
        ((320.0, 568.0), false),
        ((393.0, 852.0), false),
        ((320.0, 340.0), true),
        ((393.0, 480.0), true),
    ] {
        for category in [
            "UICTContentSizeCategoryL",
            "UICTContentSizeCategoryAccessibilityXXXL",
        ] {
            let (client, mut rt) = search(size, native, category, false);
            let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
            let session = client.selected_session();
            reveal(&mut rt);
            let action = element(&rt, RECOVERY);
            assert_eq!(action.label.as_deref(), Some("Show all sessions"));
            assert!(
                action.rect[2] >= 44.0 && action.rect[3] >= 44.0,
                "{action:?}"
            );
            assert!(action.visible[2] >= action.rect[2] - 0.5, "{action:?}");
            assert!(action.visible[3] >= action.rect[3] - 0.5, "{action:?}");
            readable_label(&rt);
            tap(&mut rt, RECOVERY, 0.3);
            recovered(&client, &rt);
            assert!(!rt.state.phone.as_ref().unwrap().keyboard);
            assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
            assert_eq!(client.selected_session(), session);
            rt.key(crate::keys::plain(Key::Text("review".into())));
            settle_ticks(&mut rt);
            assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "review");
            assert!(rt.find("phone-session-pane-@2").is_some());
            assert!(rt.find(RECOVERY).is_none());
            no_terminal_input(&client);
        }
    }
}

#[test]
fn empty_search_recovery_supports_keyboard_and_accessibility_without_creating_a_session() {
    for key in [None, Some(Key::Enter), Some(Key::Text(" ".into()))] {
        let (client, mut rt) = search((393.0, 480.0), true, "UICTContentSizeCategoryL", false);
        let _ = client.take_outbound();
        if let Some(key) = key {
            rt.key(crate::keys::plain(Key::Tab));
            settle_ticks(&mut rt);
            assert!(element(&rt, "phone-session-clear").focused);
            // Blurring the editor reveals Connections before the list.
            // Traverse the real controls rather than assuming a fixed ordinal.
            for _ in 0..8 {
                rt.key(crate::keys::plain(Key::Tab));
                settle_ticks(&mut rt);
                if element(&rt, RECOVERY).focused {
                    break;
                }
            }
            assert!(element(&rt, RECOVERY).focused);
            rt.key(crate::keys::plain(key));
        } else {
            assert!(rt.accessibility_action(RECOVERY, rune::accesskit::Action::Click, None));
        }
        settle_ticks(&mut rt);
        assert!(client.take_outbound().is_empty());
        recovered(&client, &rt);
        assert!(rt.state.connection.pending_session.is_none());
    }
}

#[test]
fn empty_search_recovery_cancellation_and_covering_modal_leave_the_filter_untouched() {
    let (client, mut rt) = search((393.0, 852.0), false, "UICTContentSizeCategoryL", false);
    let (x, y) = rt.find(RECOVERY).unwrap();
    rt.touch(1, TouchPhase::Started, x, y, 0.3);
    settle_ticks(&mut rt);
    rt.touch(1, TouchPhase::Cancelled, x, y, 0.4);
    settle_ticks(&mut rt);
    assert_eq!(
        rt.state.phone.as_ref().unwrap().query.text,
        "nothing matches"
    );
    rt.update(|d, _| d.inbox.open = true);
    settle_ticks(&mut rt);
    assert!(!rt.accessibility_action(RECOVERY, rune::accesskit::Action::Click, None));
    assert_eq!(
        rt.state.phone.as_ref().unwrap().query.text,
        "nothing matches"
    );
    no_terminal_input(&client);
}

#[test]
fn empty_search_recovery_cancels_native_composition_and_refuses_an_old_edit() {
    clear_native_composition(RECOVERY);
}

#[test]
fn empty_search_recovery_reopens_a_blurred_filter_without_opening_a_session() {
    let (client, mut rt) = search((320.0, 340.0), true, "UICTContentSizeCategoryL", false);
    rt.key(crate::keys::plain(Key::Enter));
    settle_ticks(&mut rt);
    assert!(!rt.state.phone_keyboard_visible());
    tap(&mut rt, RECOVERY, 0.3);
    recovered(&client, &rt);
    assert!(rt.state.phone_keyboard_visible());
    assert!(!rt.state.phone.as_ref().unwrap().keyboard);
    assert!(rt.state.connection.pending_session.is_none());
}

#[test]
fn empty_search_recovery_is_not_offered_before_inventory_arrives() {
    let (client, mut rt) = search((393.0, 480.0), true, "UICTContentSizeCategoryL", false);
    rt.update(|d, _| d.connection.topology = None);
    settle_ticks(&mut rt);
    assert!(rt.find("phone-session-loading").is_some());
    assert!(rt.find(RECOVERY).is_none());
    no_terminal_input(&client);
}
