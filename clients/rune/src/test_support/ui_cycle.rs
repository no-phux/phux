//! Replay stable inputs against the real view. Never persist runtime request
//! numbers: each replay answers the effect that its own host received.

use super::drive::settle_ticks;
use super::scene::Scene;
use crate::desk::phone::navigation::{Held, Page};
use crate::desk::surfaces::Surface;
use crate::desk::{Desk, SettingsCategory as Category};
use crate::mobile;
use rune::{ElementInfo, Runtime};

/// Keep an in-memory refresh pending so opening the desktop palette never
/// starts a worker to read the developer's plugin configuration.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn hold_plugin_catalog(
    desk: &mut Desk,
) -> Option<std::sync::mpsc::Sender<crate::features::plugins::Catalog>> {
    if desk.phone.is_some() {
        return None;
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    assert!(desk.plugins.actions.loading.replace(receiver).is_none());
    Some(sender)
}

fn window(phone: bool) -> Runtime<Desk> {
    let mut rt = Scene::new(str::to_owned, false).window(phone);
    settle_ticks(&mut rt);
    rt
}

/// Tree order, not a set: a move, duplicate or disappearing row matters.
pub(crate) fn keys(frame: Vec<ElementInfo>, prefix: &str) -> Vec<String> {
    frame
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.key)
        .filter(|key| key.starts_with(prefix))
        .collect()
}

pub(crate) fn session_panes(frame: Vec<ElementInfo>) -> Vec<String> {
    keys(frame, "phone-session-pane-@")
}

pub(crate) fn in_frame<'a>(frame: &'a [ElementInfo], key: &str) -> &'a ElementInfo {
    frame
        .iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no {key}"))
}

pub(crate) fn creation_rows(frame: Vec<ElementInfo>, query: &str) {
    let labels: Vec<_> = frame
        .into_iter()
        .filter(|e| !e.exiting)
        .filter(|e| matches!(&e.key, Some(k) if k.starts_with("palette-row-")))
        .map(|e| e.label.expect("palette row label"))
        .collect();
    assert_eq!(
        labels,
        [
            format!("New session “{query}”"),
            format!("Run “{query}” in a new tab")
        ]
    );
}

#[test]
fn settings() {
    use super::drive::TICK;
    use rune::accesskit::Action::Click;

    // Keep both layout passes for scroll reveals, without rasterizing the settings pages.
    let settle = |rt: &mut Runtime<Desk>| {
        let _ = rt.frame_snapshot(TICK);
        let _ = rt.frame_snapshot(TICK);
    };
    let destinations = |rt: &Runtime<Desk>| {
        let all = Category::ALL.map(Category::key);
        let mut actual = keys(rt.elements(), "settings-");
        actual.retain(|key| all.contains(&key.as_str()));
        actual
    };
    for (phone, count) in [(false, 8), (true, 7)] {
        let mut rt = window(phone);
        rt.set_system_reduced_motion(true);
        rt.update(|d, _| {
            d.toggle_galaxy();
            d.toggle_settings();
        });
        settle(&mut rt);
        let categories = Category::ALL
            .into_iter()
            .filter(|c| !phone || *c != Category::Keyboard);
        let rows: Vec<_> = categories.clone().map(Category::key).collect();
        assert_eq!(rows.len(), count);
        assert_eq!(destinations(&rt), rows);
        for category in categories {
            assert!(
                rt.accessibility_action(category.key(), Click, None),
                "{category:?}"
            );
            // Category changes can combine both ticks. Back needs the second scroll pass.
            let _ = rt.frame_snapshot(2.0 * TICK);
            let content = keys(rt.elements(), "settings-content-");
            assert_eq!(content, [category.scroller()]);
            if phone {
                assert!(rt.accessibility_action("settings-back", Click, None));
                settle(&mut rt);
                assert_eq!(destinations(&rt), rows, "after {category:?}");
            }
        }
        assert!(rt.accessibility_action("settings-close", Click, None));
        settle(&mut rt);
        assert!(!rt.state.settings_open);
        assert!(rt.find("galaxy-sky").is_some());
        assert_eq!(rt.state.surfaces().collect::<Vec<_>>(), [Surface::Galaxy]);
    }
}

#[test]
fn phone_pages() {
    use super::drive::{poll_at, pull_sessions, settle_layout};
    let mut rt = window(true);
    settle_layout(&mut rt);
    let y = pull_sessions(&mut rt);
    assert_eq!(rt.state.surfaces().next_back(), Some(Surface::PhonePull));
    assert!(crate::ui::element(&rt, "phone-navigation-page").inert);
    assert!(rt.state.modal().is_none());
    rt.touch(9, rune::TouchPhase::Cancelled, 64.0, y, 1.032);
    poll_at(&mut rt, 1.032);
    assert!(!rt.state.phone_pulling());
    assert_eq!(rt.state.phone_page(), None);
    assert!(rt.state.modal().is_none());
    super::no_terminal_input(&rt.state);
    for page in [Page::Actions, Page::Switcher, Page::Sessions] {
        let (open, key): (fn(&mut Desk), _) = match page {
            Page::Sessions => (Desk::open_phone_sessions, "phone-navigation-layer"),
            Page::Actions => (Desk::open_phone_actions, "phone-actions-layer"),
            Page::Switcher => (Desk::open_phone_switcher, "phone-switcher-layer"),
        };
        rt.update(|d, tx| {
            d.close_phone_navigation();
            open(d);
            tx.instant();
        });
        rt.frame(2.0 * super::drive::TICK);
        assert_eq!(rt.state.phone_page(), Some(page));
        assert!(rt.find(key).is_some(), "{page:?}: missing {key}");
    }
    rt.update(|d, _| d.connection.topology = Some(crate::desk::topology(vec![], vec![])));
    settle_ticks(&mut rt);
    let frame = rt.elements();
    let empty = format!("{}/", in_frame(&frame, "phone-session-empty").path);
    let heading = frame
        .into_iter()
        .find(|e| !e.exiting && e.role == "heading" && e.path.starts_with(&empty))
        .and_then(|e| e.text);
    assert_eq!(heading.as_deref(), Some("No sessions yet"));
    assert!(rt.find("phone-session-show-all").is_none());
    rt.update(|d, _| d.connection.topology = None);
    settle_ticks(&mut rt);
    assert!(rt.find("phone-session-loading").is_some());
    rt.update(|d, _| d.connection.status = phux_client_runtime::control::Status::Failed);
    settle_ticks(&mut rt);
    assert!(rt.find("phone-session-unavailable").is_some());
}

#[derive(Clone, Copy)]
enum Input {
    Hold(u32),
    Reverse,
    Remove(u32),
    Fold,
}

#[derive(Debug, PartialEq)]
struct Frame {
    rows: Vec<String>,
    menu: serde_json::Value,
    haptics: serde_json::Value,
    accepted: Option<bool>,
}

fn replay(inputs: &[Input]) -> Vec<Frame> {
    let mut rt = window(true);
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        d.native = Some(mobile::Platform::test());
        d.open_phone_sessions();
        tx.instant();
    });
    settle_ticks(&mut rt);
    let mut request = None;
    let mut frames = Vec::new();
    for &input in inputs {
        let mut accepted = None;
        match input {
            Input::Hold(id) => {
                let row = format!("phone-session-{id}");
                let at = rt.find(&row).expect("session row").into();
                rt.update(|d, tx| d.open_phone_menu(Held::Session(id), row, at, tx));
            }
            Input::Reverse => rt.update(|d, _| {
                d.connection.topology.as_mut().unwrap().sessions.reverse();
            }),
            Input::Remove(id) => rt.update(|d, _| {
                let topology = d.connection.topology.as_mut().unwrap();
                topology.sessions.retain(|s| s.id != id);
                topology.panes.retain(|p| p.session_id != id);
                super::server::terminal_resources(topology);
            }),
            Input::Fold => {
                accepted = Some(mobile::menu_pick(&mut rt, request.take().unwrap(), "fold"));
            }
        }
        settle_ticks(&mut rt);
        let effects = mobile::take_requests(&mut rt);
        if let Some(id) = effects["menu"]["request"].as_u64() {
            request = Some(id);
        }
        frames.push(Frame {
            rows: session_panes(rt.elements()),
            menu: effects["menu"]["title"].clone(),
            haptics: effects["haptics"].clone(),
            accepted,
        });
    }
    frames
}

#[test]
fn native_menu() {
    use Input::{Fold, Hold, Remove, Reverse};
    let steps = [Hold(1), Reverse, Fold];
    let frames = replay(&steps);
    assert_eq!(frames, replay(&steps));
    assert_eq!(frames[0].menu, "phux");
    assert_eq!(frames[0].haptics, serde_json::json!(["medium"]));
    assert!(frames[1].menu.is_null());
    assert_eq!(frames[2].accepted, Some(true));
    // Reverse session groups, not panes within them, then fold just the original.
    let pane = |id: u32| format!("phone-session-pane-@{id}");
    assert_eq!(frames[0].rows, [1, 2, 3, 4, 5, 6, 7].map(pane));
    assert_eq!(frames[1].rows, [6, 7, 4, 5, 1, 2, 3].map(pane));
    assert_eq!(frames[2].rows, [6, 7, 4, 5].map(pane));

    let stale = replay(&[Hold(1), Remove(1), Fold]);
    assert_eq!(stale[1].rows, [4, 5, 6, 7].map(pane));
    assert_eq!(stale[2].accepted, Some(false));
    assert_eq!(stale[2].rows, stale[1].rows);
}
