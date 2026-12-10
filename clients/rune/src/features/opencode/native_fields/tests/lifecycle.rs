//! Staleness, retirement, dismissal, modal priority, and phone integration tests
//! for OpenCode's native `UITextInput` bindings.

use rune::Key;
use rune::accesskit::Action as Accessibility;

use super::*;
use crate::desk::native_input::{Action, Bridge, done, feature_field_focused};
use crate::desk::phone::Soft;

/// Re-plug the endpoint, re-focus `q-input`, then replace the client without
/// polling: the old handle is rejected and the unsynced successor fails
/// closed before `Desk::poll`.
fn reject_successor_client_before_poll(rt: &mut Runtime<Desk>, bridge: &mut Bridge) {
    rt.update(|d, _| {
        d.features
            .opencode
            .live
            .show(&[(agent(), NATIVE.to_owned())], std::time::Instant::now());
        let _ = d.features.opencode.live.plug(&agent(), URL);
    });
    rt.frame(0.85);
    assert!(rt.accessibility_action(QUESTION_INPUT_KEY, Accessibility::Focus, None));
    rt.frame(0.86);
    let fresh_snap = bridge.snapshot(rt);
    assert_eq!(fresh_snap.kind, "field");
    let other = endpoint_server();
    rt.update(|d, _| {
        other.attach(d);
        d.show(&agent(), "work");
    });
    rt.frame(0.9);
    assert!(
        !submit(
            bridge,
            rt,
            &fresh_snap,
            Action::Text {
                text: "old conn".into(),
            },
        )
        .unwrap()
    );
    assert_eq!(
        bridge.snapshot(rt).kind,
        "none",
        "unsynced successor client fails closed before Desk::poll"
    );
    assert!(rt.state.dock().typed["frm_1/second"].text.is_empty());
}

#[test]
fn stale_connection_store_form_tab_busy_and_unwritable_events_are_rejected_without_terminal_fallback()
 {
    let (replica, mut rt, writes, _said) = fixture(false, true);
    let form = custom_question(
        "frm_1",
        vec![
            text_field("first", true, &[]),
            text_field("second", true, &[]),
        ],
    );
    rt.update(|d, _| {
        d.features.opencode.compose.pending.push(form);
    });
    rt.frame(0.5);
    assert!(rt.accessibility_action(QUESTION_INPUT_KEY, Accessibility::Focus, None));
    rt.frame(0.6);

    let mut bridge = Bridge::default();
    let tab0_snap = bridge.snapshot(&rt);
    assert_eq!(tab0_snap.kind, "field");
    assert!(
        submit(
            &mut bridge,
            &mut rt,
            &tab0_snap,
            Action::Preedit {
                text: "held".into(),
                anchor: 0,
                focus: 4,
            },
        )
        .unwrap()
    );
    let tab0_composing = bridge.snapshot(&rt);

    // Advance to tab 1 (same form, different field key): tab 0's token is stale
    // and its preedit is retired without touching tab 1.
    press(&mut rt, "q-seg-1");
    assert!(rt.accessibility_action(QUESTION_INPUT_KEY, Accessibility::Focus, None));
    rt.frame(0.7);
    assert!(bridge.reconcile(&mut rt));
    assert!(
        !rt.state.dock().typed["frm_1/first"].is_composing(),
        "old tab preedit cancelled on retarget"
    );
    assert!(
        !submit(
            &mut bridge,
            &mut rt,
            &tab0_composing,
            Action::Replace {
                expected: String::new(),
                text: "wrong tab".into(),
                anchor: 9,
                focus: 9,
            },
        )
        .unwrap()
    );
    assert!(rt.state.dock().typed["frm_1/second"].text.is_empty());

    // Losing the endpoint makes the pane unwritable: snapshot is "none",
    // never "terminal", and stale edits fail closed.
    let tab1_snap = bridge.snapshot(&rt);
    assert_eq!(tab1_snap.kind, "field");
    rt.update(|d, _| {
        d.features
            .opencode
            .live
            .show(&[], std::time::Instant::now());
    });
    rt.frame(0.8);
    let closed_snap = bridge.snapshot(&rt);
    assert_eq!(closed_snap.kind, "none", "never falls back to terminal");
    assert!(!closed_snap.wanted);
    assert!(
        !submit(
            &mut bridge,
            &mut rt,
            &tab1_snap,
            Action::Text {
                text: "after close".into(),
            },
        )
        .unwrap()
    );

    reject_successor_client_before_poll(&mut rt, &mut bridge);
    assert!(writes.try_iter().next().is_none());
    assert!(replica.client.take_outbound().is_empty());
}

#[test]
fn dismiss_and_done_blur_without_losing_draft() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.5);
    let mut bridge = Bridge::default();
    assert!(replace(&mut bridge, &mut rt, "keep draft", 10, 10).unwrap());
    let snap = bridge.snapshot(&rt);
    assert!(
        submit(
            &mut bridge,
            &mut rt,
            &snap,
            Action::Preedit {
                text: "tmp".into(),
                anchor: 0,
                focus: 3,
            },
        )
        .unwrap()
    );
    let snap = bridge.snapshot(&rt);

    // Action::Dismiss blurs prompt, cancels preedit, keeps draft, hides keyboard.
    assert!(submit(&mut bridge, &mut rt, &snap, Action::Dismiss).unwrap());
    rt.frame(0.6);
    assert!(!rt.state.composer_edit().focused && !rt.state.composer_edit().is_composing());
    assert_eq!(rt.state.composer_edit().text, "keep draft");
    assert!(!feature_field_focused(&rt.state));
    let after = bridge.snapshot(&rt);
    assert_eq!((after.kind, after.wanted), ("none", false));

    // Focus again, then tap accessory Done: same clean blur + draft kept.
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.7);
    assert!(feature_field_focused(&rt.state));
    rt.update(done);
    rt.frame(0.8);
    assert!(!rt.state.composer_edit().focused);
    assert_eq!(rt.state.composer_edit().text, "keep draft");
    assert!(!feature_field_focused(&rt.state));
}

#[test]
fn dock_close_retires_q_input_without_auto_raising_keyboard() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    let form = custom_question("frm_close", vec![text_field("note", true, &[])]);
    rt.update(|d, _| {
        d.features.opencode.compose.pending.push(form);
    });
    rt.frame(0.5);
    assert!(rt.accessibility_action(QUESTION_INPUT_KEY, Accessibility::Focus, None));
    rt.frame(0.6);
    let mut bridge = Bridge::default();
    assert_eq!(bridge.snapshot(&rt).kind, "field");
    assert!(replace(&mut bridge, &mut rt, "answer draft", 12, 12).unwrap());

    // Settle the form without refocusing the composer (as phones do when
    // DockHost::dock_refocus returns false).
    rt.update(|d, _| {
        d.features.opencode.compose.pending.clear();
    });
    rt.frame(0.7);
    assert!(bridge.reconcile(&mut rt));
    assert!(!rt.state.dock().typed["frm_close/note"].focused);
    assert_eq!(rt.state.dock().typed["frm_close/note"].text, "answer draft");
    assert!(!rt.state.composer_edit().focused && !feature_field_focused(&rt.state));
    let settled = bridge.snapshot(&rt);
    assert_eq!((settled.kind, settled.wanted), ("none", false));
}

#[test]
fn old_store_cleanup_never_cancels_replacement_stores_preedit() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.5);
    let mut old_bridge = Bridge::default();
    let old_snap = old_bridge.snapshot(&rt);
    assert_eq!(old_snap.kind, "field");

    // Replace transcript store (simulating connection switch with retained draft).
    rt.update(|d, _| {
        d.features.opencode.forget();
        d.features.opencode.active = Some(NATIVE.to_owned());
        d.features.opencode.front = Some(agent());
        d.features
            .opencode
            .live
            .show(&[(agent(), NATIVE.to_owned())], std::time::Instant::now());
        let _ = d.features.opencode.live.plug(&agent(), URL);
        d.composer_edit_mut().focused = true;
    });
    rt.frame(0.6);

    let mut new_bridge = Bridge::default();
    let new_snap = new_bridge.snapshot(&rt);
    assert_eq!(new_snap.kind, "field");
    assert!(
        submit(
            &mut new_bridge,
            &mut rt,
            &new_snap,
            Action::Preedit {
                text: "new".into(),
                anchor: 0,
                focus: 3,
            },
        )
        .unwrap()
    );
    assert!(rt.state.composer_edit().is_composing());

    // Old bridge's lifecycle cleanup must NOT cancel the new store's preedit.
    assert!(old_bridge.reconcile(&mut rt));
    old_bridge.cancel_preedit(&mut rt);
    assert!(
        rt.state.composer_edit().is_composing(),
        "old store cleanup must not cancel replacement preedit"
    );
}

#[test]
fn the_native_phone_dock_mounts_only_the_authorized_prompt_field() {
    let (replica, mut rt, writes, _said) = fixture(true, true);
    assert!(!rt.state.phone_keyboard_visible());
    let (x, y) = rt.find(PROMPT_KEY).expect("visible native prompt");
    let start = rt.clock + 0.01;
    crate::mobile::touch(&mut rt, 1, rune::TouchPhase::Started, x, y, start);
    crate::mobile::touch(&mut rt, 1, rune::TouchPhase::Ended, x, y, start + 0.05);
    rt.frame(start + 0.06);
    assert!(
        rt.state.composer_edit().focused,
        "tap at {x}, {y}; modal {:?}; field {:?}; focused {:?}",
        rt.state.modal(),
        rt.presented(PROMPT_KEY),
        rt.elements()
            .into_iter()
            .filter(|e| e.focused)
            .map(|e| e.key)
            .collect::<Vec<_>>(),
    );
    let mut bridge = Bridge::default();
    let snap = bridge.snapshot(&rt);
    assert_eq!(snap.kind, "field");
    assert_eq!(snap.label, Some("OpenCode prompt"));
    assert!(snap.wanted && snap.multiline);
    assert!(rt.state.phone_keyboard_visible());
    rt.update(|d, tx| d.soft(&Soft::Key(Key::Enter), tx));
    assert_eq!(rt.state.composer_edit().text, "\n");
    assert!(writes.try_iter().next().is_none());
    assert!(replica.client.take_outbound().is_empty());

    crate::test_support::drive::press(&mut rt, "opencode-phone-done", rune::TouchPhase::Ended);
    assert!(!rt.state.phone_keyboard_visible());
    assert!(!bridge.snapshot(&rt).wanted);
    assert_eq!(rt.state.composer_edit().text, "\n");
}

#[test]
fn non_custom_and_minimized_questions_refuse_q_input_binding() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    // Preset-only question (`custom: false`, options non-empty) has no q-input.
    let preset_only = custom_question("frm_preset", vec![text_field("pick", false, &["A"])]);
    rt.update(|d, _| {
        d.features.opencode.compose.pending.push(preset_only);
        d.dock_mut().typed_mut("frm_preset", "pick").focused = true;
    });
    rt.frame(0.5);
    assert!(resolve(&rt.state, QUESTION_INPUT_KEY, &connection_key(&rt.state)).is_none());
    assert!(!feature_field_focused(&rt.state));

    // Custom question minimized in Classic mode also refuses q-input.
    let custom = custom_question("frm_min", vec![text_field("note", true, &[])]);
    rt.update(|d, _| {
        d.features.opencode.compose.pending = vec![custom];
        d.dock_mut().minimized = true;
        d.dock_mut().typed_mut("frm_min", "note").focused = true;
    });
    rt.frame(0.6);
    assert!(resolve(&rt.state, QUESTION_INPUT_KEY, &connection_key(&rt.state)).is_none());
    assert!(!feature_field_focused(&rt.state));
}

#[test]
fn higher_modal_blocks_opencode_field_binding() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.5);
    assert!(feature_field_focused(&rt.state));

    // Opening Confirm bar outranks Modal::FeatureField.
    rt.state.pending = Some(crate::desk::Pending::Paste(
        agent(),
        "two\nlines".to_owned(),
    ));
    assert!(!feature_input_allowed(&rt.state));
    assert!(resolve(&rt.state, PROMPT_KEY, &connection_key(&rt.state)).is_none());
    assert!(!feature_field_focused(&rt.state));
    let mut bridge = Bridge::default();
    assert_eq!(bridge.snapshot(&rt).kind, "control");
}

#[test]
fn busy_question_form_refuses_q_input_binding() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    let form = custom_question("frm_busy", vec![text_field("note", true, &[])]);
    rt.update(|d, _| {
        d.features.opencode.compose.pending.push(form);
    });
    rt.frame(0.5);
    assert!(rt.accessibility_action(QUESTION_INPUT_KEY, Accessibility::Focus, None));
    rt.frame(0.6);
    let mut bridge = Bridge::default();
    let snap = bridge.snapshot(&rt);
    assert_eq!(snap.kind, "field");
    assert!(replace(&mut bridge, &mut rt, "ready", 5, 5).unwrap());

    // Submit marks the form busy (replying): q-input must immediately fail closed.
    rt.update(|d, _| d.dock_submit_form("frm_busy"));
    assert!(rt.state.dock_busy("frm_busy"));
    rt.frame(0.7);
    assert!(!feature_field_focused(&rt.state));
    let busy_snap = bridge.snapshot(&rt);
    assert_eq!(busy_snap.kind, "none");
    assert!(!busy_snap.wanted);
    assert!(
        !submit(
            &mut bridge,
            &mut rt,
            &snap,
            Action::Text {
                text: "while busy".into(),
            },
        )
        .unwrap()
    );
}

#[test]
fn escape_blurs_question_input_without_dismissing_form() {
    let (_replica, mut rt, writes, _said) = fixture(false, true);
    let form = custom_question("frm_esc", vec![text_field("note", true, &[])]);
    rt.update(|d, _| {
        d.features.opencode.compose.pending.push(form);
    });
    rt.frame(0.5);
    assert!(rt.accessibility_action(QUESTION_INPUT_KEY, Accessibility::Focus, None));
    rt.frame(0.6);
    let mut bridge = Bridge::default();
    assert!(replace(&mut bridge, &mut rt, "keep me", 7, 7).unwrap());
    let snap = bridge.snapshot(&rt);
    assert!(
        submit(
            &mut bridge,
            &mut rt,
            &snap,
            Action::Key {
                name: "Escape".into(),
                ctrl: false,
                alt: false,
                shift: false,
                command: false,
            },
        )
        .unwrap()
    );
    rt.frame(0.7);
    assert!(!rt.state.dock().typed["frm_esc/note"].focused);
    assert_eq!(rt.state.dock().typed["frm_esc/note"].text, "keep me");
    assert!(
        writes.try_iter().next().is_none(),
        "Escape blurs q-input without cancelling the question"
    );
    assert!(!feature_field_focused(&rt.state));
}

#[test]
fn empty_prompt_and_question_keys_do_not_match_other_widgets() {
    let (_replica, rt, _writes, _said) = fixture(false, true);
    let conn = connection_key(&rt.state);
    assert!(resolve(&rt.state, "palette-query", &conn).is_none());
    assert!(resolve(&rt.state, "find-query", &conn).is_none());
    assert!(resolve(&rt.state, "perm-once", &conn).is_none());
    assert!(resolve(&rt.state, "permission-card", &conn).is_none());
}

#[test]
fn direct_text_edit_key_on_feature_field_inserts_newline_on_return() {
    let (_replica, mut rt, writes, _said) = fixture(false, true);
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.5);
    let conn = connection_key(&rt.state);
    assert!(
        crate::features::native_field_active(&rt.state, &conn).is_some(),
        "focused prompt is the active feature field"
    );
    let mut bridge = Bridge::default();
    for name in ["a", "Enter", "b"] {
        let snap = bridge.snapshot(&rt);
        assert!(
            submit(
                &mut bridge,
                &mut rt,
                &snap,
                Action::Key {
                    name: name.to_owned(),
                    ctrl: false,
                    alt: false,
                    shift: false,
                    command: false,
                },
            )
            .unwrap()
        );
    }
    assert_eq!(rt.state.composer_edit().text, "a\nb");
    assert!(writes.try_iter().next().is_none());
}
