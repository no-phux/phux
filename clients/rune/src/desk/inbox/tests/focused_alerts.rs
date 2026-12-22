//! Alerting for a pane already in view (`alert_focused` / `[notifications] suppress-focused`).

use std::sync::Arc;

use phux_client_core::layout::LayoutNode;
use phux_client_runtime::Runtime;
use phux_client_runtime::control::{ControlOptions, Event};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{PaneNotify, PaneUnseen};
use rune::Tx;

use super::*;
use crate::alerts::{Policy, Sound, Target, take_posted};
use crate::desk::settings::{Category, Settings};

fn focused_desk() -> (Arc<Client>, Desk, ResourceId, ResourceId) {
    let client = Arc::new(Runtime::embedded(ControlOptions::default()));
    let mut desk = crate::test_support::window();
    let work = crate::test_support::server::session(1, "work", 1);
    let one = crate::test_support::server::pane(1, &work, "claude", None);
    let two = crate::test_support::server::pane(2, &work, "shell", None);
    let id1 = one.terminal_id.clone();
    let id2 = two.terminal_id.clone();
    desk.connection.topology = Some(crate::desk::topology(vec![work], vec![one, two]));
    desk.connection.layout = Some(LayoutNode::Leaf(id1.clone()));
    desk.focused = true;
    desk.settings.notifications = true;
    let _ = take_posted();
    let _ = crate::dock::record::take();
    (client, desk, id1, id2)
}

fn agent(terminal_id: &ResourceId, state: &str) -> Event {
    Event::AgentMetadata {
        terminal_id: terminal_id.clone(),
        value: Some(format!(r#"{{"name":"claude","state":"{state}"}}"#).into_bytes()),
    }
}

fn deliver(client: &Client, desk: &mut Desk, event: Event) {
    let mut tx = Tx::default();
    desk.apply(client, event, &mut tx);
    desk.sync_alerts();
}

#[test]
fn off_by_default_keeps_focused_pane_quiet_and_off_screen_alerting() {
    let (client, mut desk, focused, away) = focused_desk();
    assert!(!desk.settings.alert_focused);

    deliver(&client, &mut desk, agent(&focused, "working"));
    deliver(&client, &mut desk, agent(&focused, "done"));
    deliver(&client, &mut desk, agent(&focused, "blocked"));
    assert!(
        take_posted().is_empty(),
        "focused pane stays quiet when alert_focused is off"
    );

    deliver(&client, &mut desk, agent(&away, "working"));
    deliver(&client, &mut desk, agent(&away, "done"));
    let posted = take_posted();
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].id, format!("{away}:done"));
}

#[test]
fn enabled_alerts_once_per_finished_turn_in_the_focused_pane() {
    let (client, mut desk, focused, away) = focused_desk();
    desk.settings.alert_focused = true;
    // Mirror a modern server keeping phux.unseen/v1 = seen while in view.
    desk.activities.marked(&focused, Some(PaneUnseen::Seen));

    // Initial done with no prior state is not a finished turn.
    deliver(&client, &mut desk, agent(&focused, "done"));
    assert!(take_posted().is_empty());

    // Turn 1: working -> done alerts once; restated done does not repeat.
    deliver(&client, &mut desk, agent(&focused, "working"));
    assert!(take_posted().is_empty());
    deliver(&client, &mut desk, agent(&focused, "done"));
    let first = take_posted();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].id, format!("{focused}:done"));
    assert_eq!(
        first[0].target,
        Target::Terminal {
            id: focused.clone(),
            session: "work".to_owned(),
        }
    );
    assert!(
        desk.inbox_items().is_empty(),
        "focused done alerts without adding a persistent inbox card"
    );
    deliver(&client, &mut desk, agent(&focused, "done"));
    assert!(take_posted().is_empty(), "restated done must not repeat");

    // Switching away afterwards must not alert again for the same finish.
    desk.connection.layout = Some(LayoutNode::Leaf(away));
    desk.sync_alerts();
    assert!(take_posted().is_empty());

    // Turn 2 back in view: working -> done alerts once again.
    desk.connection.layout = Some(LayoutNode::Leaf(focused.clone()));
    deliver(&client, &mut desk, agent(&focused, "working"));
    deliver(&client, &mut desk, agent(&focused, "done"));
    let second = take_posted();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].id, format!("{focused}:done"));

    // Clicking the edge notification opens the focused pane.
    desk.inbox.alerts.deliver(rune_notify::Click {
        id: second[0].id.clone(),
        info: Vec::new(),
    });
    assert_eq!(
        desk.inbox.alerts.take_clicks(),
        vec![crate::alerts::Picked::Open(Target::Terminal {
            id: focused,
            session: "work".to_owned(),
        })]
    );
}

#[test]
fn muted_panes_and_disabled_notifications_stay_silent_even_when_focused() {
    let (client, mut desk, focused, _) = focused_desk();
    desk.settings.alert_focused = true;

    for mode in [PaneNotify::UnreadOnly, PaneNotify::Off] {
        desk.inbox.muted.insert(focused.clone(), mode);
        deliver(&client, &mut desk, agent(&focused, "working"));
        deliver(&client, &mut desk, agent(&focused, "done"));
        deliver(&client, &mut desk, agent(&focused, "blocked"));
        assert!(take_posted().is_empty(), "mode {mode:?} must stay silent");
    }

    desk.inbox.muted.remove(&focused);
    desk.settings.notifications = false;
    deliver(&client, &mut desk, agent(&focused, "working"));
    deliver(&client, &mut desk, agent(&focused, "done"));
    assert!(
        take_posted().is_empty(),
        "master notifications off stays silent"
    );
}

#[test]
fn sound_only_policy_plays_sound_without_a_banner_in_the_focused_pane() {
    let (client, mut desk, focused, _) = focused_desk();
    let config = phux_config_core::loader::parse_client(
        "[notifications]\nsuppress-focused = false\n\
         [rune.activity.done]\nnotify = false\nsound = \"Glass\"\n",
        std::path::Path::new("config.toml"),
    )
    .expect("parses");
    desk.notifications_file = config.notifications;
    desk.settings = desk
        .settings
        .clone()
        .over_notifications(config.notifications);
    desk.inbox.alerts.policy = Policy::new(&config.rune.activity, config.notifications);
    assert!(desk.settings.alert_focused);

    deliver(&client, &mut desk, agent(&focused, "working"));
    deliver(&client, &mut desk, agent(&focused, "done"));
    assert!(take_posted().is_empty(), "notify = false posts no banner");
    assert_eq!(
        crate::dock::record::take().played,
        vec![Sound::Named("Glass".into())]
    );
}

#[test]
fn blocked_agent_in_focused_pane_alerts_once_and_retracts_when_resumed() {
    let (client, mut desk, focused, _) = focused_desk();
    desk.settings.alert_focused = true;

    deliver(&client, &mut desk, agent(&focused, "blocked"));
    let posted = take_posted();
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].id, format!("{focused}:blocked"));

    // Still blocked: no second post.
    desk.sync_alerts();
    assert!(take_posted().is_empty());

    // Resumed and then blocked again: alerts once for the new turn.
    deliver(&client, &mut desk, agent(&focused, "working"));
    deliver(&client, &mut desk, agent(&focused, "blocked"));
    let again = take_posted();
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].id, format!("{focused}:blocked"));
}

#[test]
fn settings_toggle_persists_and_config_suppress_focused_wins() {
    let mut desk = crate::test_support::settings_window();
    assert!(!desk.settings.alert_focused);
    desk.toggle_alert_focused();
    assert!(desk.settings.alert_focused);
    assert!(Settings::load(&desk.prefs).alert_focused);

    let config = phux_config_core::loader::parse_client(
        "[notifications]\nsuppress-focused = true\n",
        std::path::Path::new("config.toml"),
    )
    .expect("parses");
    desk.notifications_file = config.notifications;
    desk.settings = Settings::load(&desk.prefs).over_notifications(config.notifications);
    assert!(!desk.settings.alert_focused, "suppress-focused = true wins");
    desk.toggle_alert_focused();
    assert!(
        !desk.settings.alert_focused,
        "config.toml owns alert_focused"
    );

    let mut rt = crate::test_support::runtime(
        crate::test_support::settings_window(),
        crate::ui::view,
        (900.0, 700.0),
        rune::Env::new(true, 1.0),
    );
    rt.update(|d, tx| {
        d.settings_category(Category::Notifications);
        tx.instant();
    });
    rt.frame(1.0);
    assert!(rt.find("set-alert-focused").is_some());
}
