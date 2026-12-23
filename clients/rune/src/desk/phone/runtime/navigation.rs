use super::*;
use crate::desk::phone::navigation::Page;
use phux_client_runtime::control::Topology;
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::frame::{CommandResult, CommandValue};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};

mod canvas;
mod create_session;
mod dismiss;
mod feedback;
mod layout;
mod names;
mod organize;
mod render;
mod responsive;
mod review;
mod rune_host;
mod search;
mod swipe;
mod switcher;
mod wheel;

/// The session a swipe went to: the one on its way to the screen, else the
/// one on it. The bars keep naming the session on screen until its grid
/// lands.
fn heading(rt: &Runtime<Desk>) -> Option<String> {
    let desk = &rt.state;
    let pending = desk.pending_switch().and_then(|(session, _)| {
        let topology = desk.connection.topology.as_ref()?;
        Some(topology.session(session)?.name.clone())
    });
    pending.or_else(|| desk.selected_session_name())
}

/// Whether local session `id` is folded in the view's fold store.
fn folded(rt: &Runtime<Desk>, id: u32) -> bool {
    crate::ui::sidebar_session_fold(&rt.state, id).is_some_and(|(_, folded)| folded)
}

/// Unfold the Sessions page's Quiet band.
fn show_quiet(desk: &mut Desk) {
    desk.toggle_fold(crate::desk::phone::navigation::QUIET, true);
}

fn inventory(rt: &mut Runtime<Desk>) {
    let session = SessionId::new(1);
    let window = WindowId::new(1);
    let snapshot = SessionSnapshot::new(session, window, ResourceId::local(1))
        .with_sessions(vec![
            SessionInfo::new(session, "budget"),
            SessionInfo::new(SessionId::new(2), "empty"),
        ])
        .with_resources(vec![
            ResourceInfo::new(ResourceId::local(1), window, 80, 24)
                .with_session(Some(session))
                .with_title(Some("editor".into())),
        ]);
    set_inventory(rt, &snapshot);
}

fn set_inventory(rt: &mut Runtime<Desk>, snapshot: &SessionSnapshot) {
    let client = rt.state.connection.client.clone().unwrap();
    let request_id = client
        .with_control(phux_client_runtime::control::ControlPlane::refresh_topology)
        .unwrap();
    client
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::OkWith(CommandValue::State(snapshot.clone())),
        })
        .unwrap();
    rt.update(|d, _| d.connection.topology = Some(Topology::from_snapshot(snapshot)));
}

/// The [`fixture`] holding the [`detailed_inventory`].
fn detailed() -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture();
    detailed_inventory(&mut rt);
    (client, rt)
}

/// [`detailed`] in a `size` point viewport at `scale`.
fn detailed_at(size: (u32, u32), scale: f32) -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = detailed();
    rt.set_viewport((size.0 as f32, size.1 as f32), scale);
    (client, rt)
}

/// The largest accessibility text size, or the default one.
const fn text_size(largest: bool) -> &'static str {
    if largest {
        "UICTContentSizeCategoryAccessibilityXXXL"
    } else {
        "UICTContentSizeCategoryL"
    }
}

fn detailed_inventory(rt: &mut Runtime<Desk>) {
    let session = SessionId::new(1);
    let window = WindowId::new(1);
    let pane = |n, session, title: &str, cwd: &str| {
        ResourceInfo::new(ResourceId::local(n), window, 80, 24)
            .with_session(Some(SessionId::new(session)))
            .with_title(Some(title.into()))
            .with_cwd(Some(cwd.into()))
    };
    set_inventory(
        rt,
        &SessionSnapshot::new(session, window, ResourceId::local(1))
            .with_sessions(vec![
                SessionInfo::new(session, "phux"),
                SessionInfo::new(SessionId::new(2), "api — authentication and permissions"),
                SessionInfo::new(SessionId::new(3), "notes"),
            ])
            .with_resources(vec![
                pane(1, 1, "editor", "/workspace/phux"),
                pane(2, 1, "Review session navigation", "/workspace/phux"),
                pane(3, 1, "Build and test", "/workspace/phux"),
                pane(4, 2, "Investigate reconnect behavior", "/workspace/api"),
                pane(5, 2, "shell", "/workspace/api"),
            ]),
    );
    rt.update(|d, _| {
        for (id, name, state) in [
            (2, "Claude", "blocked"),
            (3, "Codex", "working"),
            (4, "OpenCode", "done"),
        ] {
            d.activities.apply(
                &crate::test_support::server::agent_named(ResourceId::local(id), name, state),
                &[],
            );
        }
    });
}

#[test]
fn top_buttons_have_distinct_destinations_and_never_type_into_the_terminal() {
    let (client, mut rt) = fixture();
    inventory(&mut rt);
    settle_ticks(&mut rt);
    tap(&mut rt, "phone-back", 0.1);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert!(!rt.state.palette_open);
    assert!(
        !rt.state.phone_keyboard_visible(),
        "browsing does not summon the keyboard"
    );
    assert!(rt.find("phone-session-1").is_some());
    tap(&mut rt, "phone-navigation-close", 0.3);
    tap(&mut rt, "phone-place", 0.5);
    assert_eq!(rt.state.phone_page(), Some(Page::Switcher));
    assert!(!rt.state.palette_open);
    tap(&mut rt, "phone-switcher-close", 0.7);
    tap(&mut rt, "phone-more", 0.9);
    assert_eq!(rt.state.phone_page(), Some(Page::Actions));
    assert!(!rt.state.palette_open);
    assert!(rt.find("phone-action-NewTerminal").is_some());
    no_terminal_input(&client);
}

#[test]
fn dismissing_sessions_during_a_slow_pick_keeps_the_old_grid_inert() {
    let (_, mut rt) = detailed();
    rt.update(|d, _| {
        d.open_phone_sessions();
        d.phone_pick_pane(&ResourceId::local(3), "phux");
        assert!(d.phone_picking().is_some());
        d.close_phone_navigation();
        assert!(!d.phone_touches(&ResourceId::local(1)));
        d.open_phone_actions();
        assert_eq!(d.phone_page(), Some(Page::Actions));
    });
    rt.update(Desk::pass_pick_hold);
    assert_eq!(rt.state.phone_page(), Some(Page::Actions));
    assert!(rt.state.switch_pending());
    assert!(rt.state.switch_covers());
}

#[test]
fn a_new_pick_gets_its_own_timeout_while_the_previous_grid_is_late() {
    use crate::desk::phone::swipe::{GIVE_UP, PICK_HOLD};

    let (_, mut rt) = detailed();
    rt.update(|d, tx| {
        d.open_phone_sessions();
        d.phone_pick_pane(&ResourceId::local(3), "phux");
        d.pass_pick_hold(tx);
        assert!(d.switch_covers());
        d.clock += GIVE_UP - PICK_HOLD / 4.0;
        d.open_phone_sessions();
        d.phone_pick_pane(&ResourceId::local(2), "phux");
        d.clock += PICK_HOLD / 2.0;
        d.land_swipe(tx);
        assert!(d.switch_covers());
        assert_eq!(d.selection_target(), Some(&ResourceId::local(2)));
    });
}

#[test]
fn a_slow_pick_does_not_clear_a_newer_search() {
    let (_, mut rt) = detailed();
    rt.update(|d, tx| {
        d.open_phone_sessions();
        d.phone_pick_pane(&ResourceId::local(3), "phux");
        assert!(d.phone_picking().is_some());
        d.phone.as_mut().unwrap().query.replace_text("editor");
        d.phone_search_edited(tx);
    });
    rt.update(Desk::pass_pick_hold);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "editor");
    assert!(rt.state.phone_picking().is_none());
}

#[test]
fn rapid_cycles_accumulate_before_the_next_grid_arrives() {
    for cycle in [Desk::cycle, Desk::cycle_in_session] {
        let (_, mut rt) = detailed();
        rt.update(|d, _| {
            d.connection.tabs.list = vec![crate::desk::Tab {
                id: [1; 16],
                name: "terminal".into(),
                resources: (1..=3).map(ResourceId::local).collect(),
                active: true,
                stacked: Vec::new(),
                locked: false,
            }];
            for (step, target) in [(1, 2), (1, 3), (-1, 2), (-1, 1)] {
                cycle(d, step);
                assert_eq!(d.shown_resource(), Some(&ResourceId::local(1)));
                assert_eq!(d.selection_target(), Some(&ResourceId::local(target)));
            }
            assert!(!d.switch_pending());
        });
    }
}

#[test]
fn session_search_filters_and_drawn_keys_stay_in_the_field() {
    let (client, mut rt) = fixture();
    inventory(&mut rt);
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    tap(&mut rt, "phone-session-query", 0.1);
    for (index, c) in "empty".chars().enumerate() {
        rt.update(|d, tx| d.soft(&Soft::Char(c), tx));
        rt.frame(index as f64 / 60.0);
    }
    settle_ticks(&mut rt);
    assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "empty");
    assert!(rt.find("phone-session-1").is_none());
    assert!(rt.find("phone-session-2").is_some());
    rt.update(|d, tx| d.soft(&Soft::Key(Key::Enter), tx));
    assert!(!rt.state.phone_keyboard_visible());
    assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "empty");
    no_terminal_input(&client);
}

#[test]
fn selecting_an_empty_session_switches_the_runtime_and_clears_the_old_terminal() {
    let (client, mut rt) = fixture();
    inventory(&mut rt);
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    let _ = client.take_outbound();
    // An empty session is quiet: it is listed by name under Quiet.
    tap(&mut rt, "phone-quiet", 0.05);
    tap(&mut rt, "phone-session-2", 0.1);
    assert!(rt.state.phone_page().is_none());
    assert_eq!(
        rt.state.connection.pending_session.as_deref(),
        Some("empty")
    );
    assert_eq!(client.selected_session(), Some(2));
    rt.update(|d, _| {
        d.open_wanted(&client);
        d.refresh_layout(&client);
    });
    assert!(rt.state.connection.pending_session.is_none());
    assert!(rt.state.connection.shown.is_none());
    assert!(rt.state.connection.tabs.list.is_empty());
    no_terminal_input(&client);
}

fn click_action(rt: &mut Runtime<Desk>, key: &str) {
    assert!(rt.accessibility_action(key, rune::a11y::Action::Click, None));
    settle_ticks(rt);
    assert!(rt.state.phone_page().is_none());
}

fn open_from_actions(key: &str) -> Runtime<Desk> {
    let (client, mut rt) = fixture();
    rt.update(|d, _| d.open_phone_actions());
    settle_ticks(&mut rt);
    click_action(&mut rt, key);
    no_terminal_input(&client);
    rt
}

#[test]
fn settings_action_closes_navigation_and_opens_settings_not_command_search() {
    let rt = open_from_actions("phone-action-Settings");
    assert!(rt.state.settings_open);
    assert!(!rt.state.palette_open);
}

#[test]
fn galaxy_action_closes_navigation_and_opens_the_galaxy() {
    assert!(open_from_actions("phone-action-Galaxy").state.galaxy.open);
}

#[test]
fn a_higher_modal_owns_soft_keys_even_with_session_search_retained_underneath() {
    let (client, mut rt) = fixture();
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    tap(&mut rt, "phone-session-query", 0.1);
    rt.update(|d, _| d.inbox.open = true);
    rt.update(|d, tx| d.soft(&Soft::Char('x'), tx));
    assert_eq!(rt.state.phone.as_ref().unwrap().query.text, "");
    assert_eq!(rt.state.modal(), Some(Modal::Inbox));
    no_terminal_input(&client);
}

#[test]
fn the_native_browser_never_offers_a_nonexistent_local_mac() {
    let (_, mut rt) = fixture();
    rt.update(|d, _| {
        d.native = Some(crate::mobile::Platform::test());
        d.machines.current = Some("mini".into());
        d.open_phone_sessions();
    });
    settle_ticks(&mut rt);
    assert!(rt.find("phone-session-connections").is_some());
    assert!(
        rt.find(&format!("phone-sessions-host-{}", crate::machines::LOCAL))
            .is_none()
    );
    tap(&mut rt, "phone-session-connections", 0.1);
    assert!(rt.state.native.as_ref().unwrap().connection_requested);
    // UIKit's sheet comes up over Sessions, which waits under it.
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
}

#[test]
fn navigation_reserves_desktop_traffic_lights_but_not_a_second_native_safe_area() {
    let (_, mut rt) = fixture();
    rt.set_titlebar_inset(80.0);
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    let close = rt.presented("phone-navigation-close").unwrap().0;
    let inset = rt.presented("phone-top").unwrap().0[1];
    assert!(inset > 0.0);
    assert!(close[1] >= inset);
    rt.update(|d, tx| {
        d.native = Some(crate::mobile::Platform::test());
        tx.instant();
    });
    settle_ticks(&mut rt);
    let close = rt.presented("phone-navigation-close").unwrap().0;
    assert!(close[1] < inset, "UIKit already owns the safe area");
}
