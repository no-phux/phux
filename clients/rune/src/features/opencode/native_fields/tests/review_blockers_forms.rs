//! Regression tests for review blockers 4-7: real native touch on the
//! composer question field (`q-input`) focus handoff and abstention, ambiguous
//! multi-tab fail-closed behavior, same-URL `Conn` / reopened-form generations
//! without credentials, and desktop `--phone` keyboard toggle blurring.

use std::collections::HashSet;

use opencode_kit::client::Incoming;
use rune::TextEdit;
use rune::a11y::Action as Accessibility;
use serde_json::json;

use super::super::focus_target;
use super::*;
use crate::desk::native_input::{Action, Bridge, feature_field_focused};

#[test]
fn blocker4_real_native_phone_tap_on_q_custom_moves_focus_to_q_input_and_abstains_when_minimized() {
    let (_replica, mut rt, writes, _said) = fixture(true, true);
    let form = custom_question("frm_tap", vec![text_field("reason", true, &["Yes", "No"])]);
    rt.update(|d, _| {
        d.features.opencode.compose.pending.push(form);
    });
    rt.frame(0.05);
    crate::test_support::drive::settle_animations(&mut rt);

    // The question rests on its options, not the custom answer field.
    let mut bridge = Bridge::default();
    assert!(rt.find(QUESTION_INPUT_KEY).is_some());
    assert_eq!(bridge.snapshot(&rt).kind, "none");
    assert!(!feature_field_focused(&rt.state));

    // Real native touch on `q-input` focuses it, syncs the dock's TextEdit
    // focus, and binds Bridge without sending.
    tap_native(&mut rt, QUESTION_INPUT_KEY);
    let _ = bridge.reconcile(&mut rt);
    rt.frame(0.05);
    let snap = bridge.snapshot(&rt);
    assert_eq!((snap.kind, snap.wanted), ("field", true));
    assert!(rt.state.dock().typed["frm_tap/reason"].focused);
    assert!(feature_field_focused(&rt.state));
    assert!(replace(&mut bridge, &mut rt, "typed on phone", 14, 14).unwrap());
    assert_eq!(
        rt.state.dock().typed["frm_tap/reason"].text,
        "typed on phone"
    );
    assert!(writes.try_iter().next().is_none());

    // Focus lingering on the pressable question footer (which enabled `q-input`)
    // hands focus to the mounted textbox; other focus abstains.
    let mounted = HashSet::from([QUESTION_INPUT_KEY.to_owned()]);
    assert_eq!(
        focus_target(&rt.state, &mounted, Some("question-footer")),
        Some(QUESTION_INPUT_KEY)
    );
    assert_eq!(focus_target(&rt.state, &mounted, Some("q-opt-0")), None);
    assert_eq!(
        focus_target(&rt.state, &mounted, Some(QUESTION_INPUT_KEY)),
        None
    );

    // Minimized question unmounts `q-input` and must abstain.
    rt.update(|d, _| {
        minimize(d, "frm_tap", true);
    });
    rt.frame(0.05);
    assert!(rt.find(QUESTION_INPUT_KEY).is_none());
    assert!(resolve(&rt.state, QUESTION_INPUT_KEY, &connection_key(&rt.state)).is_none());
    assert_eq!(
        focus_target(&rt.state, &mounted, Some("question-footer")),
        None
    );
    let _ = bridge.reconcile(&mut rt);
    rt.frame(0.05);
    assert_eq!(bridge.snapshot(&rt).kind, "none");
    assert!(!feature_field_focused(&rt.state));

    // Preset-only question (`custom: false`) has no `q-input` and must abstain.
    let preset_only = custom_question("frm_preset_only", vec![text_field("pick", false, &["A"])]);
    rt.update(|d, _| {
        minimize(d, "frm_tap", false);
        d.features.opencode.compose.pending = vec![preset_only];
        d.dock_mut().typed_mut("frm_preset_only", "pick").focused = true;
    });
    rt.frame(0.05);
    assert!(rt.find(QUESTION_INPUT_KEY).is_none());
    assert!(resolve(&rt.state, QUESTION_INPUT_KEY, &connection_key(&rt.state)).is_none());
    assert_eq!(
        focus_target(&rt.state, &mounted, Some("question-footer")),
        None
    );
    let _ = bridge.reconcile(&mut rt);
    rt.frame(0.05);
    assert_eq!(bridge.snapshot(&rt).kind, "none");
    assert!(!feature_field_focused(&rt.state));
}

#[test]
fn blocker5_ambiguous_multi_tab_question_focus_fails_closed_and_never_copies_fields() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    let form = custom_question(
        "frm_ambig",
        vec![
            text_field("first", true, &[]),
            text_field("second", true, &[]),
        ],
    );
    rt.update(|d, _| {
        d.features.opencode.compose.pending.push(form);
        *d.dock_mut().typed_mut("frm_ambig", "first") = TextEdit::new("first text");
        d.dock_mut().typed_mut("frm_ambig", "first").focused = true;
        *d.dock_mut().typed_mut("frm_ambig", "second") = TextEdit::new("second text");
        d.dock_mut().typed_mut("frm_ambig", "second").focused = true;
        d.dock_mut().tab = 1;
    });
    rt.frame(0.5);

    assert!(
        active_question_field(&rt.state).is_none(),
        "multiple focused tabs in one form are ambiguous and must fail closed"
    );
    assert!(resolve(&rt.state, QUESTION_INPUT_KEY, &connection_key(&rt.state)).is_none());
    assert!(!feature_field_focused(&rt.state));
    assert_eq!(rt.state.dock().typed["frm_ambig/first"].text, "first text");
    assert_eq!(
        rt.state.dock().typed["frm_ambig/second"].text,
        "second text"
    );
}

#[test]
fn blocker6_same_url_new_conn_generation_invalidates_old_handles() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.5);
    let mut bridge = Bridge::default();
    let old_snap = bridge.snapshot(&rt);
    assert_eq!(old_snap.kind, "field");
    let old_id = resolve(&rt.state, PROMPT_KEY, &connection_key(&rt.state))
        .unwrap()
        .identity();

    // Replace Conn at the exact same URL: identity must change and reject old handle.
    rt.update(|d, _| {
        let _ = d.features.opencode.live.plug(&agent(), URL);
    });
    rt.frame(0.6);
    let new_id = resolve(&rt.state, PROMPT_KEY, &connection_key(&rt.state))
        .unwrap()
        .identity();
    assert_ne!(
        old_id, new_id,
        "new Conn at same URL needs distinct identity"
    );
    assert!(
        !submit(
            &mut bridge,
            &mut rt,
            &old_snap,
            Action::Replace {
                expected: String::new(),
                text: "stale conn".into(),
                anchor: 10,
                focus: 10,
            },
        )
        .unwrap(),
        "stale handle from previous Conn at same URL must be rejected"
    );
    assert!(rt.state.composer_edit().text.is_empty());

    // Live credentialed Conn at the same URL bumps generation without leaking secret.
    rt.update(|d, _| {
        let target = crate::features::opencode::live::Target {
            url: URL.to_owned(),
            secret: Some(phux_protocol::agent_endpoint::EndpointSecret::new(
                "hunter2-secret".to_owned(),
            )),
            remote: false,
        };
        d.features.opencode.live.connect(&agent(), target, None);
    });
    rt.frame(0.65);
    let cred_field = resolve(&rt.state, PROMPT_KEY, &connection_key(&rt.state)).unwrap();
    let cred_id = cred_field.identity();
    let cred_dbg = format!("{cred_field:?}");
    assert_ne!(cred_id, new_id);
    assert!(!cred_id.contains("hunter2") && !cred_dbg.contains("hunter2"));
}

#[test]
fn blocker6_reopened_form_generation_invalidates_old_handles() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.5);

    // Settled and reopened form with identical form_id and fields must reject
    // old handles and never let old cleanup cancel the reopened form's preedit.
    let form_json = json!({
        "id": "frm_reopen",
        "sessionID": NATIVE,
        "title": "Question",
        "fields": [{
            "key": "note",
            "title": "Note",
            "kind": "text",
            "custom": true,
            "required": true,
            "options": []
        }]
    });
    rt.update(|d, _| {
        d.features.opencode.compose.hear(
            &Incoming::Event {
                ty: "form.created".into(),
                data: form_json.clone(),
            },
            0,
            |_| false,
        );
    });
    rt.frame(0.7);
    assert!(rt.accessibility_action(QUESTION_INPUT_KEY, Accessibility::Focus, None));
    rt.frame(0.8);
    let mut old_bridge = Bridge::default();
    let old_form_snap = old_bridge.snapshot(&rt);
    assert_eq!(old_form_snap.kind, "field");

    rt.update(|d, _| {
        d.features.opencode.compose.hear(
            &Incoming::Event {
                ty: "form.replied".into(),
                data: json!({ "id": "frm_reopen" }),
            },
            0,
            |_| false,
        );
        d.features.opencode.compose.hear(
            &Incoming::Event {
                ty: "form.created".into(),
                data: form_json,
            },
            0,
            |_| false,
        );
    });
    rt.frame(0.9);
    assert!(rt.accessibility_action(QUESTION_INPUT_KEY, Accessibility::Focus, None));
    rt.frame(1.0);
    let mut new_bridge = Bridge::default();
    let new_form_snap = new_bridge.snapshot(&rt);
    assert!(
        submit(
            &mut new_bridge,
            &mut rt,
            &new_form_snap,
            Action::Preedit {
                text: "fresh".into(),
                anchor: 0,
                focus: 5,
            },
        )
        .unwrap()
    );
    assert!(old_bridge.reconcile(&mut rt));
    old_bridge.cancel_preedit(&mut rt);
    assert!(
        rt.state.dock().typed["frm_reopen/note"].is_composing(),
        "old form cleanup must not cancel reopened form's preedit"
    );
    assert!(
        !submit(
            &mut old_bridge,
            &mut rt,
            &old_form_snap,
            Action::Replace {
                expected: String::new(),
                text: "old form".into(),
                anchor: 8,
                focus: 8,
            },
        )
        .unwrap(),
        "reopened form with same id must reject old handle"
    );
    assert!(rt.state.dock().typed["frm_reopen/note"].is_composing());
}

#[test]
fn blocker7_mobile_prompt_tap_binds_and_edits_the_native_prompt() {
    let (_replica, mut rt, writes, _said) = fixture(true, true);
    tap_native(&mut rt, PROMPT_KEY);
    let mut bridge = Bridge::default();
    assert!(bridge.reconcile(&mut rt));
    rt.frame(0.05);
    let snap = bridge.snapshot(&rt);
    assert_eq!((snap.kind, snap.label), ("field", Some("OpenCode prompt")));
    assert!(replace(&mut bridge, &mut rt, "tapped prompt", 13, 13).unwrap());
    assert_eq!(rt.state.composer_edit().text, "tapped prompt");
    assert!(rt.state.composer_edit().focused && feature_field_focused(&rt.state));
    assert!(writes.try_iter().next().is_none(), "tap never sends");
}

#[test]
fn blocker5_duplicate_field_keys_fail_closed() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    rt.update(|d, _| {
        d.features.opencode.compose.pending.push(custom_question(
            "frm_dupe",
            vec![text_field("same", true, &[]), text_field("same", true, &[])],
        ));
        d.dock_mut().typed_mut("frm_dupe", "same").focused = true;
    });
    rt.frame(0.5);
    assert!(
        active_question_field(&rt.state).is_none(),
        "duplicate field keys are ambiguous and must fail closed"
    );
    assert!(resolve(&rt.state, QUESTION_INPUT_KEY, &connection_key(&rt.state)).is_none());
}

#[test]
fn blocker7_desktop_phone_toggle_keyboard_blurs_feature_field() {
    let (_replica, mut rt, _writes, _said) = fixture(true, false);
    rt.state.phone.as_mut().unwrap().keyboard = true;
    press(&mut rt, PROMPT_KEY);
    rt.frame(0.05);
    assert!(rt.state.composer_edit().focused && feature_field_focused(&rt.state));
    assert!(rt.state.phone_keyboard_visible());

    rt.update(|d, tx| {
        session_view::composer::ComposerHost::composer_edit_mut(d)
            .replace_text("keep desktop phone draft");
        d.toggle_keyboard(tx);
    });
    rt.frame(0.05);
    assert!(
        !rt.state.composer_edit().focused,
        "desktop --phone toggle_keyboard must blur the focused feature field"
    );
    assert!(!feature_field_focused(&rt.state) && !rt.state.phone_keyboard_visible());
    assert_eq!(rt.state.composer_edit().text, "keep desktop phone draft");
    assert!(
        rt.state.phone.as_ref().unwrap().keyboard,
        "blurring a feature field must leave the terminal keyboard preference intact"
    );
}
