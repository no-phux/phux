use super::*;

fn refused(rt: &mut Runtime<Desk>, request: u64) {
    assert!(!crate::mobile::menu_pick(rt, request, "fold"));
    assert!(!folded(rt, 2));
}

#[test]
fn native_menu_navigation_round_trip_revokes_the_old_answer() {
    let (_, mut rt, request) = asked();
    crate::mobile::menu_dismiss(&mut rt, request);
    rt.update(|d, _| d.close_phone_navigation());
    open(&mut rt);
    refused(&mut rt, request);
}

#[test]
fn native_menu_answer_expires_on_a_new_pick_before_the_grid_arrives() {
    let (_, mut rt, request) = asked();
    crate::mobile::menu_dismiss(&mut rt, request);
    rt.update(|d, _| d.phone_pick_pane(&ResourceId::local(3), "phux"));
    assert!(rt.state.phone_picking().is_some());
    refused(&mut rt, request);
}

#[test]
fn native_menu_answer_expires_on_a_new_search() {
    let (_, mut rt, request) = asked();
    crate::mobile::menu_dismiss(&mut rt, request);
    rt.update(|d, tx| {
        d.phone.as_mut().unwrap().query.replace_text("editor");
        d.phone_search_edited(tx);
    });
    refused(&mut rt, request);
}

#[test]
fn native_menu_inactive_round_trip_revokes_the_old_answer() {
    let (_, mut rt, request) = asked();
    crate::mobile::set_active(&mut rt, false);
    crate::mobile::set_active(&mut rt, true);
    refused(&mut rt, request);
}

#[test]
fn native_menu_reconnect_revokes_the_old_answer() {
    let (client, mut rt, request) = asked();
    rt.update(|d, _| assert!(d.reopen_after_reconnect(&client)));
    refused(&mut rt, request);
}

#[test]
fn native_menu_replacement_revokes_the_old_answer() {
    let (_, mut rt, request) = asked();
    rt.update(|d, _| d.replace_connection(crate::desk::link::Replacement::Retry));
    refused(&mut rt, request);
}

#[test]
fn native_menu_checks_live_transport_before_the_next_poll() {
    let (client, mut rt, request) = asked();
    client.with_control(|control| control.connection_lost(None));
    refused(&mut rt, request);
    assert!(crate::mobile::take_requests(&mut rt)["menu_request"].is_null());
}

#[test]
fn native_menu_rejects_changed_client_epoch_server_and_target_identity() {
    use crate::test_support::terminal::Replica;

    // Keep only one window on the test thread's stack at a time.
    fn reject_after(change: fn(&mut Desk)) {
        let (_, mut rt, request) = asked();
        change(&mut rt.state);
        refused(&mut rt, request);
    }

    reject_after(|d| d.connection.epoch += 1);
    reject_after(|d| d.link.server += 1);
    reject_after(|d| d.connection.client = Some(Replica::new(120, 40, 1).client));
    reject_after(|d| {
        let sessions = &mut d.connection.topology.as_mut().unwrap().sessions;
        let target = sessions.iter_mut().find(|s| s.id == 2).unwrap();
        target.key = Some(phux_protocol::ids::SessionKey::new([99; 16]).unwrap());
    });
}

#[test]
fn native_menu_rejects_unoffered_verbs_without_consuming_the_request() {
    let (_, mut rt, _) = asked();
    let request = hold_request(&mut rt, "phone-session-pane-@3", 2.0);
    assert!(!crate::mobile::menu_pick(&mut rt, request, "fold"));
    assert_eq!(
        menu(&rt),
        Some(Held::Pane(ResourceId::local(3), "phux".into()))
    );
    assert!(crate::mobile::menu_pick(&mut rt, request, "open"));
    assert!(rt.state.phone_page().is_none());
    assert!(rt.state.switch_covers());
}

#[test]
fn native_menu_can_dismiss_without_selection_and_a_new_hold_gets_new_identity() {
    let (_, mut rt, request) = asked();
    crate::mobile::menu_dismiss(&mut rt, request);
    crate::mobile::menu_dismiss(&mut rt, request);
    assert_eq!(menu(&rt), None);
    assert!(!folded(&rt, 2));
    let next = hold_request(&mut rt, "phone-session-2", 2.0);
    assert_ne!(request, next);
    refused(&mut rt, request);
    assert!(crate::mobile::menu_pick(&mut rt, next, "fold"));
}

#[test]
fn native_menu_preserves_a_satellite_panes_open_only_offer() {
    let (_, mut rt) = fixture();
    set_inventory(
        &mut rt,
        &SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
            .with_resources(vec![
                ResourceInfo::new(
                    ResourceId::satellite("build-box", 7),
                    WindowId::new(0),
                    80,
                    24,
                )
                .with_title(Some("editor".into())),
            ]),
    );
    rt.update(|d, _| d.native = Some(crate::mobile::Platform::test()));
    open(&mut rt);
    hold(&mut rt, "phone-session-pane-build-box/@7", 0.1);
    let ask = crate::mobile::take_requests(&mut rt)["menu"].clone();
    let request = ask["request"].as_u64().expect("satellite request");
    let items = ask["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], "open");
    assert!(!crate::mobile::menu_pick(&mut rt, request, "close"));
    assert!(crate::mobile::menu_pick(&mut rt, request, "open"));
}

#[test]
fn native_menu_close_after_visual_dismissal_still_names_the_original_pane() {
    let (_, mut rt, _) = asked();
    rt.update(|d, _| d.settings.confirm_close = true);
    let request = hold_request(&mut rt, "phone-session-pane-@3", 2.0);
    crate::mobile::menu_dismiss(&mut rt, request);
    assert!(crate::mobile::menu_pick(&mut rt, request, "close"));
    assert_eq!(
        rt.state.pending,
        Some(crate::desk::Pending::Close(ResourceId::local(3)))
    );
    assert!(!crate::mobile::menu_pick(&mut rt, request, "close"));
    assert!(rt.state.phone_page().is_none());
}
