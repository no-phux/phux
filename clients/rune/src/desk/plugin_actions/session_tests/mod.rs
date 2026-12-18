//! Actual Rune input/render paths with a real external stdio child. Embedded
//! protocol clients are explicit: these do not claim private-server parity.
mod creation;
mod fixture;
mod health;
mod legacy;
mod owned;
mod reads;
mod recovery;
mod resize;
use crate::desk::Desk;
use fixture::{Package, id, invoke, until, window};
use phux_plugin::wire::{Effect, PickItem};

fn choices() -> Effect {
    Effect::Pick {
        title: "Choose a project file".into(),
        items: vec![
            PickItem {
                id: "original".into(),
                label: "alpha.rs".into(),
                detail: "Source module".into(),
            },
            PickItem {
                id: "chosen".into(),
                label: "bravo.rs".into(),
                detail: "Portable extension adapter".into(),
            },
        ],
    }
}
fn prompt(d: &Desk) -> bool {
    d.plugins
        .dialogue
        .as_ref()
        .is_some_and(|d| d.prompt.is_some())
}
fn done(d: &Desk) -> bool {
    d.plugins.dialogue.is_none()
}
fn key(rt: &mut rune::Runtime<Desk>, key: rune::Key) {
    rt.key(crate::keys::plain(key));
    rt.frame(0.016);
}
fn click(rt: &mut rune::Runtime<Desk>, target: &str) {
    let (x, y) = rt
        .find(target)
        .unwrap_or_else(|| panic!("missing native target {target}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.016);
}

#[test]
fn native_extension_key_picker_search_pointer_and_text_input() {
    let package = Package::new(vec![
        choices(),
        Effect::Input {
            title: "Project name".into(),
            initial: String::new(),
        },
    ]);
    let (client, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, prompt);
    assert!(rt.find("extension-query").is_some());
    key(&mut rt, rune::Key::Text("bravo".into()));
    assert_eq!(
        rt.state
            .plugins
            .dialogue
            .as_ref()
            .unwrap()
            .prompt
            .as_ref()
            .unwrap()
            .hits()
            .len(),
        1
    );
    click(&mut rt, "extension-choice-0");
    until(&mut rt, |d| {
        d.plugins
            .dialogue
            .as_ref()
            .and_then(|d| d.prompt.as_ref())
            .is_some_and(|p| p.title == "Project name")
    });
    key(&mut rt, rune::Key::Text("portable\nsecond line".into()));
    click(&mut rt, "extension-submit");
    until(&mut rt, done);
    let replies = package.replies();
    assert_eq!(replies[0]["result"]["value"]["id"], "chosen");
    assert_eq!(
        replies[1]["result"]["value"]["text"],
        "portable\nsecond line"
    );
    crate::test_support::assert_no_typing(&client);
}

#[test]
fn native_extension_escape_cancels_pick_and_input_without_terminal_input() {
    let package = Package::new(vec![
        choices(),
        Effect::Input {
            title: "Optional name".into(),
            initial: "draft".into(),
        },
    ]);
    let (client, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, prompt);
    key(&mut rt, rune::Key::Escape);
    until(&mut rt, |d| {
        d.plugins
            .dialogue
            .as_ref()
            .and_then(|d| d.prompt.as_ref())
            .is_some_and(|p| p.title == "Optional name")
    });
    key(&mut rt, rune::Key::Escape);
    until(&mut rt, done);
    assert!(
        package
            .replies()
            .iter()
            .all(|reply| reply["result"]["status"] == "cancelled")
    );
    crate::test_support::assert_no_typing(&client);
}

#[test]
fn native_extension_focus_is_local_and_paste_keeps_original_execution_until_ack() {
    let package = Package::new(vec![
        Effect::FocusPane { pane: "@2".into() },
        Effect::Paste {
            text: "original execution".into(),
        },
    ]);
    let (client, mut rt) = window();
    package.install(&mut rt);
    let (_, other) = window();
    invoke(&mut rt);
    until(&mut rt, |d| {
        d.plugins
            .dialogue
            .as_ref()
            .is_some_and(|d| matches!(d.waiting, Some(super::Waiting::Paste { .. })))
    });
    assert_eq!(rt.state.shown_resource(), Some(&id(2)));
    assert_eq!(
        other.state.shown_resource(),
        Some(&id(1)),
        "another client's focus is independent"
    );
    let Some(super::Waiting::Paste { delivery, .. }) =
        rt.state.plugins.dialogue.as_ref().unwrap().waiting
    else {
        panic!("paste did not await a receipt")
    };
    let frames = crate::wire_fixture::outbound(&client);
    assert!(!frames.is_empty());
    let request=frames.iter().find_map(|frame| match frame {
        phux_protocol::wire::frame::FrameKind::Command { request_id, command: phux_protocol::wire::frame::Command::ApplyInput { terminal_id, events, .. } } => {
            assert_eq!(terminal_id,&id(1),"actual input targets the captured pane, not later focus");
            assert!(matches!(&events[0], phux_protocol::input::InputEvent::Paste(event) if event.trust == phux_protocol::input::paste::PasteTrust::Untrusted && event.data == b"original execution"));
            Some(*request_id)
        }
        _ => None,
    }).expect("acknowledged ApplyInput command");
    assert_eq!(
        rt.state.plugins.dialogue.as_ref().unwrap().scope.resource,
        id(1)
    );
    assert_eq!(
        package.replies().len(),
        1,
        "queueing input cannot fabricate success"
    );
    let _ = delivery;
    client
        .feed(phux_protocol::wire::frame::FrameKind::CommandResult {
            request_id: request,
            result: phux_protocol::wire::frame::CommandResult::Ok,
        })
        .unwrap();
    until(&mut rt, done);
    assert_eq!(package.replies()[1]["result"]["value"]["kind"], "pasted");
}

#[test]
fn native_extension_disconnect_and_catalog_replacement_retire_stale_continuations() {
    for replacement in [false, true] {
        let package = Package::new(vec![choices()]);
        let (client, mut rt) = window();
        package.install(&mut rt);
        invoke(&mut rt);
        until(&mut rt, prompt);
        let d = rt.state.plugins.dialogue.as_ref().unwrap();
        let serial = d.serial;
        let request = d.prompt.as_ref().unwrap().request;
        if replacement {
            let mut loaded =
                super::contributions::Loaded::read(&rt.state.plugins.actions.config, 2).unwrap();
            loaded.snapshot.entries.clear();
            loaded.snapshot.manifests.clear();
            rt.update(|d, _| {
                d.install_action_catalog(Ok(loaded));
            });
        } else {
            client.with_control(|control| control.connection_lost(None));
            rt.update(|d, tx| {
                d.poll(1.0, tx);
            });
        }
        crate::test_support::drive::settle_animations(&mut rt);
        assert!(rt.state.plugins.dialogue.is_none());
        assert!(rt.find("extension-query").is_none());
        rt.state
            .answer_plugin_prompt(serial, request, Some("chosen".into()));
        assert!(
            rt.state.plugins.dialogue.is_none(),
            "late UI cannot revive a retired invocation"
        );
    }
}

#[test]
fn native_extension_reload_removes_old_default_chord_and_rejects_old_palette_commit() {
    let package = Package::new(vec![choices()]);
    let (_, mut rt) = window();
    package.install(&mut rt);
    let stale = rt
        .state
        .plugins
        .actions
        .items(&rt.state.features.keys)
        .next()
        .unwrap()
        .target;
    let mut loaded =
        super::contributions::Loaded::read(&rt.state.plugins.actions.config, 2).unwrap();
    loaded.snapshot.entries.clear();
    loaded.snapshot.manifests.clear();
    loaded.keys = crate::keys::Keymap::default();
    rt.state.install_action_catalog(Ok(loaded));
    invoke(&mut rt);
    assert!(rt.state.plugins.dialogue.is_none());
    rt.update(|d, tx| d.palette_run_target(stale.clone(), tx));
    assert!(rt.state.plugins.dialogue.is_none());
    assert!(
        !package.dir.path().join("hello.json").exists(),
        "a retired row cannot launch the child"
    );
}

#[test]
fn native_extension_visual_review_frames() {
    let package = Package::new(vec![
        choices(),
        Effect::Input {
            title: "Context for the sidecar".into(),
            initial: "Captured pane @1".into(),
        },
    ]);
    let (_, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, prompt);
    let gpu = crate::test_support::gpu();
    crate::test_support::server::paint_frame(
        gpu,
        &mut rt,
        crate::test_support::SIZE,
        1.0,
        "extensions",
        (
            "picker",
            "External stdio child requests a native searchable picker",
        ),
    );
    key(&mut rt, rune::Key::Text("bravo".into()));
    crate::test_support::server::paint_frame(
        gpu,
        &mut rt,
        crate::test_support::SIZE,
        1.0,
        "extensions",
        ("search", "Native editor filters stable plugin choices"),
    );
    key(&mut rt, rune::Key::Escape);
    until(&mut rt, |d| {
        d.plugins
            .dialogue
            .as_ref()
            .and_then(|d| d.prompt.as_ref())
            .is_some_and(|p| p.items.is_none())
    });
    crate::test_support::server::paint_frame(
        gpu,
        &mut rt,
        crate::test_support::SIZE,
        1.0,
        "extensions",
        (
            "input",
            "Native text input with cancellation and pointer submission",
        ),
    );
    key(&mut rt, rune::Key::Escape);
    until(&mut rt, done);
    health::open(&mut rt);
    crate::test_support::server::paint_frame(
        gpu,
        &mut rt,
        crate::test_support::SIZE,
        1.0,
        "extensions",
        (
            "health",
            "Native shared health distinguishes registered contributions from unknown package/server observers",
        ),
    );
}
