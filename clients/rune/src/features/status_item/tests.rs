use super::*;
use phux_client_runtime::control::Event;

fn asked(
    rt: &mut rune::Runtime<Desk>,
    client: &phux_client_runtime::Client,
) -> phux_protocol::ids::ResourceId {
    rt.state.connection.topology = client.topology();
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    rt.update(|d, _| {
        d.activities.apply(
            &Event::AgentAsked {
                terminal_id: terminal.clone(),
                question_id: "q".into(),
                text: "Run checks?".into(),
                suggestions: vec![],
                waiting_seconds: None,
                resource: None,
            },
            &[],
        );
    });
    terminal
}

#[test]
fn the_icon_counts_what_waits_and_lists_it_first() {
    let (client, mut rt) = crate::test_support::input_fixture();
    let idle = rt.state.status_menu();
    assert_eq!(idle.title, "");
    assert_eq!(idle.tooltip, "phux: nothing waiting");
    assert_eq!(
        idle.items.first(),
        Some(&TrayItem::action("none", "Nothing waiting").enabled(false))
    );
    assert_eq!(
        idle.items.last(),
        Some(&TrayItem::action(SHOW, "Show phux"))
    );
    asked(&mut rt, &client);
    let menu = rt.state.status_menu();
    assert_eq!(menu.title, "1");
    assert_eq!(menu.tooltip, "phux: 1 waiting");
    assert_eq!(menu.waiting.len(), 1);
    assert!(
        matches!(&menu.items[0], TrayItem::Action { id, enabled: true, .. } if id == "wait/0"),
        "{:?}",
        menu.items[0]
    );
    assert!(menu.items.iter().any(
        |item| matches!(item, TrayItem::Action { id, .. } if id == "phux://dock/new-session")
    ));
}

#[test]
fn the_icon_is_up_only_while_the_setting_is_on() {
    let (_client, mut rt) = crate::test_support::input_fixture();
    rt.update(|d, _| d.sync_status_item());
    assert!(rt.state.features.status_item.shown().is_none());
    rt.update(|d, _| {
        d.settings.mac.menu_bar_icon = true;
        d.sync_status_item();
    });
    assert!(rt.state.features.status_item.shown().is_some());
    rt.update(|d, _| {
        d.settings.mac.menu_bar_icon = false;
        d.sync_status_item();
    });
    assert!(rt.state.features.status_item.shown().is_none());
}

#[test]
fn picking_a_waiting_row_shows_its_terminal() {
    let (client, mut rt) = crate::test_support::input_fixture();
    let terminal = asked(&mut rt, &client);
    rt.update(|d, _| {
        d.settings.mac.menu_bar_icon = true;
        d.sync_status_item();
    });
    let before = crate::alerts::BROUGHT.get();
    rt.update(|d, tx| {
        d.features.status_item.queue("wait/0".into());
        // Stale or forged picks do nothing.
        d.features.status_item.queue("wait/9".into());
        d.features.status_item.queue("wait/x".into());
        assert!(d.follow_status_item(tx));
    });
    assert_eq!(crate::alerts::BROUGHT.get(), before + 1);
    assert_eq!(
        rt.state.connection.shown.as_ref().map(|s| &s.resource),
        Some(&terminal)
    );
    rt.update(|d, tx| assert!(!d.follow_status_item(tx)));
}

#[test]
fn the_glyph_is_a_drawn_template() {
    let pixels = glyph_pixels();
    assert_eq!(pixels.len(), (SIDE * SIDE * 4) as usize);
    let inked = pixels.chunks(4).filter(|px| px[3] == 255).count();
    assert!((200..900).contains(&inked), "{inked} pixels inked");
    // Clear at the corners, inked on the frame's edge.
    assert!(!inked_at(0.5, 0.5));
    assert!(inked_at(7.5, 22.5));
    assert!(clipped(&"x".repeat(80)).ends_with('…'));
    assert_eq!(clipped(&"x".repeat(80)).chars().count(), TITLE_CHARS);
}

fn inked_at(x: f32, y: f32) -> bool {
    inked(x, y)
}
