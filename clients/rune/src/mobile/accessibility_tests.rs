//! A reader's verbs on the phone: keyed elements a native control never
//! covers, and the two gestures `VoiceOver` takes from the screen.

use std::sync::Arc;

use super::*;
use crate::test_support::drive::settle_springs;
use crate::test_support::scene::Scene;
use phux_client_core::layout::{ArrangementDoc, Group, LayoutNode, LayoutState};
use phux_client_runtime::Client;
use phux_protocol::ids::ResourceId;
use rune::rune_json::Value;

/// The populated phone in the native host over a session the server laid
/// out as two tabs of one terminal each, the first on screen.
fn phone() -> (Arc<Client>, rune::Runtime<State>) {
    let mut scene = Scene::organized(str::to_owned, false);
    let groups = (1u8..=2)
        .map(|n| {
            let state = LayoutState {
                tree: Some(LayoutNode::Leaf(ResourceId::local(u32::from(n)))),
                ..LayoutState::default()
            };
            Group::with_id([n; 16], format!("tab {n}"), state)
        })
        .collect();
    let client = scene.replica.client.clone();
    crate::test_support::arranged::arrange(&client, 3, &ArrangementDoc::from_groups(groups));
    let mut phone = crate::desk::phone::Phone::default();
    phone.keyboard = false;
    scene.desk.phone = Some(phone);
    scene.desk.native = Some(crate::mobile::Platform::test());
    let env = rune::Env::new(true, 2.0);
    let mut rt = crate::test_support::live::live(scene.desk, (393.0, 852.0), env);
    rt.update(Scene::arrive(scene.topology, scene.agents));
    rt.update(|d, _| d.relayout());
    settle_springs(&mut rt);
    (client, rt)
}

fn node(rt: &rune::Runtime<State>, key: &str) -> Value {
    let tree = rt.accessibility_json();
    crate::ui::keyed(&tree, key)
        .cloned()
        .unwrap_or_else(|| panic!("no {key} in the tree"))
}

/// The verb that runs `node`'s custom action named `name`.
fn custom(node: &Value, name: &str) -> String {
    let actions = node["customActions"].as_array().expect("custom actions");
    let action = actions.iter().find(|a| a["description"] == name);
    let id = action.and_then(|a| a["id"].as_i64());
    format!(
        "custom:{}",
        id.unwrap_or_else(|| panic!("no {name}: {node}"))
    )
}

fn act(rt: &mut rune::Runtime<State>, key: &str, verb: &str) -> bool {
    let done = accessibility_action(rt, key, verb);
    settle_springs(rt);
    done
}

/// The pane the window asked the server to show.
fn asked(rt: &rune::Runtime<State>) -> Option<&ResourceId> {
    rt.state.connection.wanted.as_ref().map(|(id, _)| id)
}

fn open_sessions(rt: &mut rune::Runtime<State>) {
    rt.update(|d, tx| {
        d.open_phone_sessions();
        tx.instant();
    });
    settle_springs(rt);
}

#[test]
fn a_reader_opens_a_sessions_row_that_no_native_press_reaches() {
    let (_client, mut rt) = phone();
    open_sessions(&mut rt);
    let row = "phone-session-pane-@2";
    assert_eq!(node(&rt, row)["role"], "button");
    assert!(
        !crate::mobile::press(&mut rt, row),
        "press serves only native controls"
    );
    assert!(act(&mut rt, row, "click"));
    // Once its pane has had a moment to come.
    rt.update(crate::desk::Desk::pass_pick_hold);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.phone_page(), None, "picking a row closes the page");
    assert_eq!(
        asked(&rt),
        Some(&ResourceId::local(2)),
        "its pane is asked for"
    );
}

#[test]
fn a_reader_renames_moves_and_closes_a_phone_tab_from_the_rotor() {
    let (client, mut rt) = phone();
    let key = crate::ui::element_keys::phone_tab(1);
    let tab = node(&rt, &key);
    let names: Vec<_> = (tab["customActions"].as_array().into_iter().flatten())
        .map(|a| a["description"].as_str().unwrap_or_default())
        .collect();
    // The last of two tabs: it moves left only.
    assert_eq!(names, ["Rename tab", "Move tab left", "Close tab"], "{tab}");
    assert!(act(&mut rt, &key, &custom(&tab, "Rename tab")));
    assert!(rt.find("rename-field").is_some(), "its rename field opens");
    assert!(act(&mut rt, "", "escape"), "an unedited name goes");
    assert!(rt.find("rename-field").is_none());
    let _ = crate::test_support::sent(&client);
    let tab = node(&rt, &key);
    assert!(act(&mut rt, &key, &custom(&tab, "Close tab")));
    let asked = rt.state.pending.is_some();
    assert!(
        asked || !crate::test_support::sent(&client).is_empty(),
        "the close asks first or reaches the server"
    );
}

#[test]
fn escape_takes_the_page_on_top_and_leaves_a_typed_reply() {
    let (_client, mut rt) = phone();
    assert!(!act(&mut rt, "", "escape"), "nothing over the terminal");
    open_sessions(&mut rt);
    assert!(act(&mut rt, "", "escape"));
    assert_eq!(rt.state.phone_page(), None);
    rt.update(|d, tx| {
        d.toggle_inbox();
        tx.instant();
    });
    settle_springs(&mut rt);
    rt.update(|d, _| d.inbox.reply = rune::TextEdit::new("on it"));
    assert!(
        !act(&mut rt, "", "escape"),
        "discarding a reply is a decision"
    );
    assert!(rt.state.inbox.open);
    rt.update(|d, _| d.inbox.reply = rune::TextEdit::new(""));
    assert!(act(&mut rt, "", "escape"));
    assert!(!rt.state.inbox.open);
}

#[test]
fn three_finger_swipes_page_tabs_then_sessions_as_a_finger_does() {
    let (_client, mut rt) = phone();
    assert!(!act(&mut rt, "", "page-back"), "nothing before the first");
    assert!(act(&mut rt, "", "page-forward"));
    assert_eq!(
        asked(&rt),
        Some(&ResourceId::local(2)),
        "the next tab first"
    );
    // On the last tab, the next session over.
    rt.update(|d, _| {
        for (at, tab) in d.connection.tabs.list.iter_mut().enumerate() {
            tab.active = at == 1;
        }
    });
    assert!(act(&mut rt, "", "page-forward"));
    assert_eq!(asked(&rt), Some(&ResourceId::local(4)), "website's pane");
    open_sessions(&mut rt);
    assert!(
        !act(&mut rt, "", "page-back"),
        "a page over the terminal holds it"
    );
}

#[test]
fn a_reader_reaches_a_rows_menu_and_folds_a_session() {
    let (_client, mut rt) = phone();
    open_sessions(&mut rt);
    let header = node(&rt, "phone-session-1");
    assert!(
        header["states"].to_string().contains("expanded"),
        "{header}"
    );
    assert!(act(&mut rt, "phone-session-1", "collapse"));
    let header = node(&rt, "phone-session-1");
    assert!(
        header["states"].to_string().contains("collapsed"),
        "{header}"
    );
    assert!(act(&mut rt, "phone-session-pane-@4", "context-menu"));
    let menu = rt.state.phone.as_ref().and_then(|p| p.menu.as_ref());
    assert!(menu.is_some(), "the hold menu opens for the native host");
}

#[test]
fn unknown_verbs_and_keys_queue_nothing() {
    let (_client, mut rt) = phone();
    let key = crate::ui::element_keys::phone_tab(1);
    for (key, verb) in [
        (key.as_str(), "shake"),
        (key.as_str(), "custom:rename"),
        (key.as_str(), "custom:7"),
        ("no-such-key", "click"),
        ("", "click"),
    ] {
        assert!(!accessibility_action(&mut rt, key, verb), "{key} {verb}");
    }
}
