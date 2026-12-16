//! Slash commands (desktop and phone) and native timeline performance/feel
//! invariants: server + built-in command discovery, `/` popover filtering and
//! keyboard/tap selection, `/api/session/:id/command` dispatch, built-in
//! actions, `command.updated` invalidation, optimistic local user echo,
//! prompt history, `transcript_changed_from`, `assistive()` / `PoseOnly`,
//! `display_hz()`, and `is_timeline_visible()`.

use opencode_kit::client::{Incoming, Write};
use opencode_kit::model::Message;
use rune::{Key, Mods};
use serde_json::json;
use session_view::TimelineHost as _;
use session_view::composer::ComposerHost as _;
use session_view::pickers::{Kind, PickerHost as _};

use super::super::super::live::catalog::Catalog;
use super::pickers::{info, picking};
use super::writes::{Lanes, key, press, refused, type_text, writing};
use super::*;

const URL: &str = "http://127.0.0.1:9";
const DIR: &str = "/work/phux";

fn catalog_with_commands() -> Catalog {
    let mut cat = super::pickers::catalog();
    cat.commands = Some(json!([
        { "name": "review", "description": "Review code changes" },
        { "name": "init", "description": "Initialize project instructions" },
    ]));
    cat
}

pub(super) fn ready_with_commands() -> (Replica, Runtime<Desk>, Lanes) {
    let (replica, mut rt, lanes) = writing(true);
    lanes.say(&mut rt, info("build", "sonnet"));
    let (to, asked) = rt.state.features.opencode.live.catalog_lane(URL);
    assert_eq!(asked, [DIR]);
    to.send(catalog_with_commands()).unwrap();
    settle(&mut rt);
    (replica, rt, lanes)
}

#[test]
fn slash_popover_opens_filters_navigates_and_dismisses_without_blur() {
    let (_replica, mut rt, _lanes) = ready_with_commands();
    press(&mut rt, "prompt");
    type_text(&mut rt, "/");
    assert!(rt.find("opencode-slash").is_some(), "popover opens on /");
    assert!(rt.find("slash-review").is_some(), "server command listed");
    assert!(
        rt.find("slash-builtin.compact").is_some(),
        "built-in command listed"
    );

    // Filter down to /review
    type_text(&mut rt, "rev");
    assert!(rt.find("slash-review").is_some());
    assert!(rt.find("slash-init").is_none());

    // Escape closes popover without blurring the composer
    key(&mut rt, Key::Escape, Mods::default());
    assert!(
        rt.find("opencode-slash").is_none(),
        "Escape dismisses popover"
    );
    assert!(
        rt.state.composer_edit().focused,
        "Escape leaves composer focused"
    );

    // Editing again reopens popover and Tab completes `/review `
    key(&mut rt, Key::Backspace, Mods::default());
    assert!(rt.find("opencode-slash").is_some());
    key(&mut rt, Key::Tab, Mods::default());
    assert_eq!(rt.state.composer_edit().text, "/review ");
    assert!(
        rt.find("opencode-slash").is_none(),
        "trailing space closes inline popover"
    );
}

#[test]
fn editing_a_slash_query_moves_accessibility_and_tab_to_the_best_match() {
    let (_replica, mut rt, _lanes) = ready_with_commands();
    rt.update(|d, _| {
        d.set_assistive_reader(true);
    });
    let active = |rt: &Runtime<Desk>| {
        let tree = rt.accessibility_json();
        crate::ui::keyed(&tree, "prompt").unwrap()["activeDescendant"].clone()
    };
    press(&mut rt, "prompt");
    type_text(&mut rt, "/");
    key(&mut rt, Key::Down, Mods::default());
    assert_eq!(active(&rt), "slash-init");
    type_text(&mut rt, "r");
    assert!(
        rt.find("slash-init").is_some(),
        "still matches by description"
    );
    assert_eq!(active(&rt), "slash-review");
    key(&mut rt, Key::Tab, Mods::default());
    assert_eq!(rt.state.composer_edit().text, "/review ");
}

#[test]
fn server_slash_command_dispatches_via_prompt_command_and_does_not_block_follow_ups() {
    let (_replica, mut rt, lanes) = ready_with_commands();
    press(&mut rt, "prompt");
    type_text(&mut rt, "/review main --strict");
    key(&mut rt, Key::Enter, Mods::default());
    let writes = lanes.taken();
    let id = match writes.as_slice() {
        [Write::Send { session, prompt }] => {
            assert_eq!(session, NATIVE);
            assert_eq!(prompt.command.as_deref(), Some("review"));
            assert_eq!(prompt.text, "main --strict");
            prompt.id.clone().expect("command id")
        }
        other => panic!(
            "expected Write::Send with command, got {} writes",
            other.len()
        ),
    };
    assert_eq!(rt.state.composer_edit().text, "");
    assert!(texts(&rt).contains("Running /review…"));

    // Long-running command does not block sending a normal follow-up prompt.
    type_text(&mut rt, "also check tests");
    key(&mut rt, Key::Enter, Mods::default());
    let follow = lanes.taken();
    assert!(matches!(
        follow.as_slice(),
        [Write::Send { prompt, .. }] if prompt.command.is_none() && prompt.text == "also check tests"
    ));

    // Completing the server command clears its running status.
    lanes.say(
        &mut rt,
        Incoming::PromptAccepted {
            session: NATIVE.to_owned(),
            id,
        },
    );
    assert!(!texts(&rt).contains("Running /review…"));
}

#[test]
fn exact_server_command_and_failed_command_restore_draft() {
    let (_replica, mut rt, lanes) = ready_with_commands();
    press(&mut rt, "prompt");
    // Exact server command + Enter dispatches immediately without requiring a second Enter.
    type_text(&mut rt, "/init");
    assert!(rt.find("opencode-slash").is_some());
    key(&mut rt, Key::Enter, Mods::default());
    let id = match lanes.taken().as_slice() {
        [Write::Send { prompt, .. }] => {
            assert_eq!(prompt.command.as_deref(), Some("init"));
            assert_eq!(prompt.text, "");
            prompt.id.clone().unwrap()
        }
        other => panic!(
            "expected immediate /init command, got {} writes",
            other.len()
        ),
    };

    let error = refused(400, &format!("/api/session/{NATIVE}/command"));
    lanes.say(
        &mut rt,
        Incoming::SendFailed {
            session: NATIVE.to_owned(),
            id,
            error,
        },
    );
    assert_eq!(rt.state.composer_edit().text, "/init");
    assert!(texts(&rt).contains("Not sent:"));
}

#[test]
fn builtin_slash_commands_and_paths_behave_cleanly() {
    let (_replica, mut rt, lanes) = ready_with_commands();
    press(&mut rt, "prompt");

    // /compact sends Write::Compact
    type_text(&mut rt, "/compact");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(matches!(
        lanes.taken().as_slice(),
        [Write::Compact { session, .. }] if session == NATIVE
    ));
    assert!(texts(&rt).contains("Compacting session…"));

    // /rename with title and bare /rename both send Write::Rename
    type_text(&mut rt, "/rename Fresh title");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(matches!(
        lanes.taken().as_slice(),
        [Write::Rename { session, title }] if session == NATIVE && title == "Fresh title"
    ));

    type_text(&mut rt, "/rename");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(matches!(
        lanes.taken().as_slice(),
        [Write::Rename { session, title }] if session == NATIVE && title.is_empty()
    ));

    // /reload sends Write::Reload and surfaces Incoming::Status
    type_text(&mut rt, "/reload");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(matches!(lanes.taken().as_slice(), [Write::Reload]));
    lanes.say(&mut rt, Incoming::Status("Configuration reloaded".into()));
    assert!(texts(&rt).contains("Configuration reloaded"));

    // /model opens the model picker
    type_text(&mut rt, "/model");
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.pickers().open(), Some(Kind::Model));
    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.pickers().open(), None);

    // Unix paths and unknown slash words stay ordinary prompts
    press(&mut rt, "prompt");
    type_text(&mut rt, "/usr/bin/env bash");
    assert!(
        rt.find("opencode-slash").is_none(),
        "paths do not open slash menu"
    );
    key(&mut rt, Key::Enter, Mods::default());
    assert!(matches!(
        lanes.taken().as_slice(),
        [Write::Send { prompt, .. }] if prompt.command.is_none() && prompt.text == "/usr/bin/env bash"
    ));
}

#[test]
fn command_updated_event_refreshes_catalog() {
    let (_replica, mut rt, lanes) = ready_with_commands();
    lanes.event(
        &mut rt,
        "command.updated",
        json!({ "location": { "directory": DIR } }),
    );
    let (to, asked) = rt.state.features.opencode.live.catalog_lane(URL);
    assert_eq!(asked, [DIR], "command.updated triggers catalog refresh");
    let mut updated = catalog_with_commands();
    updated.commands = Some(json!([
        { "name": "deploy", "description": "Deploy staging" }
    ]));
    to.send(updated).unwrap();
    settle(&mut rt);

    press(&mut rt, "prompt");
    type_text(&mut rt, "/dep");
    assert!(rt.find("slash-deploy").is_some());
}

#[test]
fn phone_slash_commands_open_popover_and_dispatch() {
    let mut agents = vec![(agent(), "opencode", NATIVE)];
    let replica = endpoint_server();
    list_agents_on(&replica.client, &replica.terminal, &agents);
    agents.clear();
    let mut desk = replica.window().with_phone(true);
    desk.settings_open = false;
    replica.show(&mut desk);
    desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        crate::test_support::PHONE,
        rune::Env::new(true, SCALE),
    );
    rt.on_key = Some(Desk::key);
    settle(&mut rt);
    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    let (writes, said) = rt.state.features.opencode.live.plug(&agent(), URL);
    settle(&mut rt);

    said.send(info("build", "sonnet")).unwrap();
    settle(&mut rt);
    let (to, asked) = rt.state.features.opencode.live.catalog_lane(URL);
    assert_eq!(asked, [DIR], "phone fetches command catalog");
    to.send(catalog_with_commands()).unwrap();
    settle(&mut rt);

    press(&mut rt, "prompt");
    type_text(&mut rt, "/rev");
    assert!(
        rt.find("slash-review").is_some(),
        "phone shows slash popover"
    );
    press(&mut rt, "slash-review");
    assert_eq!(rt.state.composer_edit().text, "/review ");
    type_text(&mut rt, "HEAD");
    press(&mut rt, "opencode-phone-send");
    let sent: Vec<Write> = writes.try_iter().collect();
    assert!(matches!(
        sent.as_slice(),
        [Write::Send { prompt, .. }] if prompt.command.as_deref() == Some("review") && prompt.text == "HEAD"
    ));
}

#[test]
fn native_timeline_host_perf_and_optimistic_send_invariants() {
    let (_replica, mut rt, lanes) = picking(true);
    let p = session_view::palette::pal(true);

    // 1. assistive() defaults to false so PoseOnly retained GPU layer is active.
    assert!(!rt.state.assistive());
    assert!(
        rt.state.timeline_pose_layer_id(&p, NATIVE).is_some(),
        "PoseOnly retained layer must be enabled when screen reader is off"
    );
    rt.update(|d, _| {
        d.set_assistive_reader(true);
    });
    assert!(rt.state.assistive());
    assert!(rt.state.timeline_pose_layer_id(&p, NATIVE).is_none());
    rt.update(|d, _| {
        d.set_assistive_reader(false);
    });

    // 2. display_hz() and smooth_timeline() / reduced_motion() / is_timeline_visible()
    crate::features::opencode::set_display_hz(120.0);
    assert_eq!(rt.state.display_hz(), Some(120.0));
    assert!(rt.state.smooth_timeline());
    assert!(rt.state.is_timeline_visible());
    rt.update(|d, _| d.settings_open = true);
    assert!(!rt.state.is_timeline_visible());
    rt.update(|d, _| d.settings_open = false);
    assert!(rt.state.is_timeline_visible());

    // 3. Optimistic local user message appears immediately on idle send and rolls back on SendFailed.
    let before_len = rt.state.transcript(NATIVE).unwrap().messages.len();
    let v0 = rt.state.transcript_version(NATIVE).unwrap();
    press(&mut rt, "prompt");
    type_text(&mut rt, "instant echo");
    key(&mut rt, Key::Enter, Mods::default());
    let after_len = rt.state.transcript(NATIVE).unwrap().messages.len();
    let v1 = rt.state.transcript_version(NATIVE).unwrap();
    assert_eq!(after_len, before_len + 1, "optimistic user bubble appended");
    assert_eq!(
        rt.state.transcript_changed_from(NATIVE, v0),
        Some(before_len),
        "incremental changed_from narrows to the appended message"
    );
    assert_eq!(
        rt.state.transcript_changed_from(NATIVE, v1),
        Some(after_len),
        "unchanged version returns messages.len()"
    );
    let sent_id = match lanes.taken().as_slice() {
        [Write::Send { prompt, .. }] => prompt.id.clone().unwrap(),
        other => panic!("expected Write::Send, got {} writes", other.len()),
    };
    assert!(matches!(
        rt.state.transcript(NATIVE).unwrap().messages.last(),
        Some(Message::User { id, text }) if id == &sent_id && text.as_live_str() == Some("instant echo")
    ));

    // Streaming delta reports narrow changed_from index instead of None.
    let error = refused(500, &format!("/api/session/{NATIVE}/prompt"));
    lanes.say(
        &mut rt,
        Incoming::SendFailed {
            session: NATIVE.to_owned(),
            id: sent_id,
            error,
        },
    );
    assert_eq!(
        rt.state.transcript(NATIVE).unwrap().messages.len(),
        before_len,
        "optimistic user bubble rolled back on SendFailed"
    );

    // 4. Prompt history Up recalls the sent prompt.
    rt.update(|d, _| {
        *d.composer_edit_mut() = rune::TextEdit::default();
        d.composer_edit_mut().focused = true;
    });
    settle(&mut rt);
    key(&mut rt, Key::Up, Mods::default());
    assert_eq!(rt.state.composer_edit().text, "instant echo");
}
