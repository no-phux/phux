//! Phone destinations while the writable OpenCode prompt holds the keyboard:
//! the top bar may take the screen, and the after-frame native lifecycle
//! retires the old input without touching the draft. Every higher foreground
//! owner, a dock or picker, and a stale source still refuse it.

use phux_protocol::native_agent::{NativeCapabilities, NativeQuestion, NativeView};
use rune::accesskit::Action as Accessibility;

use super::*;
use crate::desk::native_input::{Bridge, feature_field_focused};
use crate::desk::phone::navigation::Page;

fn focus_prompt(rt: &mut Runtime<Desk>, draft: &str) -> Bridge {
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.02);
    assert!(feature_field_focused(&rt.state));
    assert!(prompt_navigation_allowed(&rt.state));
    let mut bridge = Bridge::default();
    let end = draft.encode_utf16().count();
    assert!(replace(&mut bridge, rt, draft, end, end).unwrap());
    bridge
}

fn composing_prompt(rt: &mut Runtime<Desk>) -> Bridge {
    let mut bridge = focus_prompt(rt, "keep me");
    let snap = bridge.snapshot(rt);
    let preedit = Action::Preedit {
        text: "かな".into(),
        anchor: 0,
        focus: 2,
    };
    assert!(submit(&mut bridge, rt, &snap, preedit).unwrap());
    assert!(rt.state.composer_edit().is_composing());
    bridge
}

#[test]
fn native_model_search_owns_only_this_drawer_visit() {
    use session_view::pickers::PickerHost as _;
    let (_replica, mut rt, writes, _said) = fixture(true, true);
    let mut bridge = focus_prompt(&mut rt, "keep me");
    let prompt = bridge.snapshot(&rt);
    tap_native(&mut rt, "model");
    crate::test_support::drive::settle_animations(&mut rt);
    tap_native(&mut rt, SEARCH_KEY);
    let search = bridge.snapshot(&rt);
    assert_eq!(search.label, Some("Search models"));
    assert!(!search.multiline && search.wanted);
    assert_ne!(search.token, prompt.token);
    assert!(replace(&mut bridge, &mut rt, "haiku", 5, 5).unwrap());
    assert_eq!(rt.state.pickers().search.text, "haiku");
    let stale = bridge.snapshot(&rt);
    rt.update(|d, _| {
        d.close_picker(false);
        d.open_picker(Kind::Model);
    });
    settle_navigation(&mut rt, &bridge);
    tap_native(&mut rt, SEARCH_KEY);
    for old in [prompt, stale] {
        assert!(
            !submit(
                &mut bridge,
                &mut rt,
                &old,
                Action::Paste {
                    text: "stale".into()
                }
            )
            .unwrap()
        );
    }
    assert_eq!(rt.state.composer_edit().text, "keep me");
    assert!(writes.try_recv().is_err());
}

fn assert_back_blocked(rt: &mut Runtime<Desk>) {
    assert!(crate::mobile::press(rt, "phone-back"));
    rt.frame(0.02);
    assert_eq!(rt.state.phone_page(), None);
}

fn settle_navigation(rt: &mut Runtime<Desk>, bridge: &Bridge) {
    rt.frame(0.02);
    bridge.reconcile(rt);
    rt.frame(0.02);
}

#[test]
fn native_back_from_focused_prompt_opens_sessions_and_retires_its_input() {
    let (replica, mut rt, writes, _said) = fixture(true, true);
    assert_eq!(rt.state.phone_page(), None);
    let mut bridge = focus_prompt(&mut rt, "keep me");
    let initial = bridge.snapshot(&rt);
    let select = Action::Selection {
        anchor: 4,
        focus: 1,
    };
    assert!(submit(&mut bridge, &mut rt, &initial, select).unwrap());
    let old = bridge.snapshot(&rt);
    assert_eq!((old.anchor, old.focus), (4, 1));
    assert_eq!(old.kind, "field");
    assert_eq!(old.label, Some("OpenCode prompt"));
    assert!(old.wanted);
    let shown = rt.state.shown_resource().cloned();
    let remembered_keyboard = rt.state.phone.as_ref().unwrap().keyboard;

    // Exactly the Rust entry point the real UIButton bridge invokes.
    let before = rt.clock;
    assert!(crate::mobile::press(&mut rt, "phone-back"));
    settle_navigation(&mut rt, &bridge);
    let elapsed = rt.clock - before;
    assert!((elapsed - 0.04).abs() < 1e-6, "navigation took {elapsed}s");

    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.shown_resource().cloned(), shown);
    assert_eq!(rt.state.composer_edit().text, "keep me");
    assert!(!rt.state.composer_edit().focused);
    let next = bridge.snapshot(&rt);
    assert!(!next.wanted);
    assert_ne!(next.token, old.token);
    assert_eq!(
        rt.state.phone.as_ref().unwrap().keyboard,
        remembered_keyboard
    );
    let stale = Action::Text {
        text: "stale".into(),
    };
    assert!(!submit(&mut bridge, &mut rt, &old, stale).unwrap());
    assert_eq!(rt.state.composer_edit().text, "keep me");
    assert!(writes.try_iter().next().is_none());
    assert!(replica.client.take_outbound().is_empty());
    assert_reopened_selection(&mut rt, &mut bridge, &old);
}

fn assert_reopened_selection(rt: &mut Runtime<Desk>, bridge: &mut Bridge, old: &Snapshot) {
    // Refocus through the same bridge without reseeding the draft.
    tap_native(rt, &format!("phone-session-pane-{}", agent()));
    settle_navigation(rt, bridge);
    assert_eq!(rt.state.phone_page(), None);
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.02);
    let after = bridge.snapshot(rt);
    assert_ne!(old.token, after.token);
    assert_eq!(after.label, Some("OpenCode prompt"));
    assert!(after.wanted);
    assert_eq!(after.text, "keep me");
    assert_eq!((after.anchor, after.focus), (4, 1));
    assert!(!submit(bridge, rt, old, Action::SelectAll).unwrap());
    assert_eq!(bridge.snapshot(rt), after);
}

#[test]
fn native_more_and_switch_entry_share_the_focused_prompt_admission() {
    for (control, page) in [
        ("phone-more", Page::Actions),
        ("phone-place", Page::Switcher),
    ] {
        let (_replica, mut rt, writes, _said) = fixture(true, true);
        let mut bridge = focus_prompt(&mut rt, "keep me");

        assert!(
            if control == "phone-place" {
                rt.accessibility_action(control, Accessibility::Click, None)
            } else {
                crate::mobile::press(&mut rt, control)
            },
            "{control} takes the press"
        );
        settle_navigation(&mut rt, &bridge);

        assert_eq!(rt.state.phone_page(), Some(page), "{control}");
        assert_eq!(rt.state.composer_edit().text, "keep me", "{control}");
        assert!(!rt.state.composer_edit().focused, "{control}");
        assert!(!bridge.snapshot(&rt).wanted, "{control}");
        assert!(writes.try_iter().next().is_none(), "{control}");
    }
}

#[test]
fn feature_retirement_cancels_composition_and_keeps_the_committed_draft() {
    let (_replica, mut rt, writes, _said) = fixture(true, true);
    let _bridge = composing_prompt(&mut rt);

    // The prompt's own widget is gone (a page now has the screen): the
    // feature retirement, not a host blur, drops the transient composition.
    let mounted = std::collections::HashSet::from(["phone-field-idle".to_owned()]);
    assert!(crate::features::native_field_needs_retire_unmounted(
        &rt.state, &mounted
    ));
    rt.update(|d, _| {
        assert!(crate::features::native_field_retire_unmounted(d, &mounted));
    });
    assert_eq!(rt.state.composer_edit().text, "keep me");
    assert!(!rt.state.composer_edit().is_composing());
    assert!(!rt.state.composer_edit().focused);
    assert!(writes.try_iter().next().is_none());
}

#[test]
fn higher_foreground_owners_still_block_native_back_and_switch_entry() {
    let (_replica, mut rt, _writes, _said) = fixture(true, true);
    let _bridge = focus_prompt(&mut rt, "keep draft");

    // A question outranks the field, and Back must not blur it.
    rt.update(|d, _| {
        d.pending = Some(crate::desk::Pending::Paste(
            agent(),
            "two\nlines".to_owned(),
        ));
    });
    assert_back_blocked(&mut rt);
    assert!(rt.state.composer_edit().focused);
    assert_eq!(rt.state.composer_edit().text, "keep draft");
    rt.update(|d, _| {
        d.open_phone_switcher();
    });
    assert_eq!(rt.state.phone_page(), None);
    assert!(rt.state.phone.as_ref().unwrap().switcher.is_none());
    rt.update(|d, _| d.pending = None);
    rt.frame(0.02);

    // The phone's own picker covers the page.
    rt.update(|d, _| d.phone.as_mut().unwrap().picker = true);
    assert_back_blocked(&mut rt);
    rt.update(|d, _| d.phone.as_mut().unwrap().picker = false);
    rt.frame(0.02);

    // Search owns keys.
    rt.update(|d, _| d.connection.find_query.focused = true);
    assert_back_blocked(&mut rt);
    rt.update(|d, _| d.connection.find_query.focused = false);
    rt.frame(0.02);
}

#[test]
fn native_back_cancels_composition_and_keeps_the_committed_draft() {
    let (_replica, mut rt, writes, _said) = fixture(true, true);
    let bridge = composing_prompt(&mut rt);

    assert!(crate::mobile::press(&mut rt, "phone-back"));
    settle_navigation(&mut rt, &bridge);

    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.composer_edit().text, "keep me");
    assert!(!rt.state.composer_edit().is_composing());
    assert!(!rt.state.composer_edit().focused);
    assert!(writes.try_iter().next().is_none());
}

#[test]
fn permission_and_custom_question_docks_never_obtain_the_prompt_exception() {
    let (_replica, mut rt, _writes, _said) = fixture(true, true);
    let _bridge = focus_prompt(&mut rt, "keep draft");

    // A permission dock is the OpenCode feature field, never the prompt.
    rt.update(|d, tx| {
        d.features
            .opencode
            .compose
            .pending
            .push(permission("per_nav"));
        session_view::dock::permission::sync(d);
        session_view::dock::morph(d, tx);
        tx.focus(session_view::dock::permission::PERMISSION_FOCUS, true);
    });
    rt.frame(0.02);
    assert!(crate::features::opencode::owns_keys(&rt.state));
    assert!(!prompt_navigation_allowed(&rt.state));
    assert_back_blocked(&mut rt);

    // A focused custom answer (`q-input`) is not the prompt either.
    let form = custom_question("frm_nav", vec![text_field("note", true, &[])]);
    rt.update(|d, _| {
        d.features.opencode.compose.pending = vec![form];
    });
    rt.frame(0.03);
    assert!(rt.accessibility_action(QUESTION_INPUT_KEY, Accessibility::Focus, None));
    rt.frame(0.02);
    assert!(rt.state.dock().typed["frm_nav/note"].focused);
    assert!(crate::features::opencode::owns_keys(&rt.state));
    assert!(!prompt_navigation_allowed(&rt.state));
    assert_back_blocked(&mut rt);
    assert!(
        rt.state.dock().typed["frm_nav/note"].focused,
        "a blocked Back must not blur the answer"
    );
}

#[test]
fn acp_takeover_does_not_obtain_the_prompt_exception() {
    let (replica, mut rt, _writes, _said) = fixture(true, true);
    let _bridge = focus_prompt(&mut rt, "keep draft");

    let acp_q = NativeQuestion {
        id: "acp_nav".into(),
        kind: "editor".into(),
        title: "ACP Editor".into(),
        message: "Provide details".into(),
        options: vec![],
        questions: vec![],
        fields: serde_json::Value::Null,
    };
    let view = NativeView {
        activation: "act_nav".into(),
        backend: "acp".into(),
        connected: true,
        capabilities: NativeCapabilities {
            questions: true.into(),
            ..Default::default()
        },
        turn_id: Some("turn_nav".into()),
        provider_session_id: Some(NATIVE.into()),
        questions: vec![acp_q],
    };
    let terminal = replica.terminal;
    rt.update(|d, _| {
        d.inbox.questions.views.insert(terminal, (agent(), view));
        d.inbox.questions.reconcile();
    });
    rt.frame(0.03);
    assert!(crate::features::opencode::owns_keys(&rt.state));
    assert!(!prompt_navigation_allowed(&rt.state));

    assert_back_blocked(&mut rt);
    assert_eq!(rt.state.composer_edit().text, "keep draft");
}

#[test]
fn unqualified_feature_field_is_not_admitted_as_the_prompt() {
    let (_replica, mut rt, writes, _said) = fixture(true, true);
    let mut bridge = focus_prompt(&mut rt, "keep draft");

    // A successor client is attached without polling: the feature still owns
    // keys, but the old prompt no longer qualifies. That unqualified
    // Modal::FeatureField must not obtain the prompt exception.
    let other = endpoint_server();
    rt.update(|d, _| {
        other.attach(d);
        d.show(&agent(), "work");
    });
    rt.frame(0.02);
    assert!(!feature_field_focused(&rt.state));
    assert!(crate::features::opencode::owns_keys(&rt.state));
    assert!(!prompt_navigation_allowed(&rt.state));
    assert_eq!(bridge.snapshot(&rt).kind, "none");

    assert_back_blocked(&mut rt);
    assert_eq!(rt.state.composer_edit().text, "keep draft");
    assert!(rt.state.composer_edit().focused);
    assert!(writes.try_iter().next().is_none());
}

#[test]
fn read_only_front_falls_back_to_the_normal_none_navigation_path() {
    let (replica, mut rt, writes, _said) = fixture(true, true);
    let mut bridge = focus_prompt(&mut rt, "keep draft");

    // No writer: there is no writable prompt, so no feature field claims the
    // keyboard. Back stays available through the ordinary no-modal path.
    rt.update(|d, _| {
        d.features
            .opencode
            .live
            .show(&[], std::time::Instant::now());
    });
    rt.frame(0.03);
    assert!(!feature_field_focused(&rt.state));
    assert!(!prompt_navigation_allowed(&rt.state));

    assert!(crate::mobile::press(&mut rt, "phone-back"));
    settle_navigation(&mut rt, &bridge);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.composer_edit().text, "keep draft");
    assert!(!rt.state.composer_edit().focused);
    assert_eq!(bridge.snapshot(&rt).kind, "none");
    assert!(writes.try_iter().next().is_none());
    assert!(replica.client.take_outbound().is_empty());
}

#[test]
fn done_then_back_still_takes_the_existing_unblocked_path() {
    let (_replica, mut rt, _writes, _said) = fixture(true, true);
    let _bridge = focus_prompt(&mut rt, "keep me");
    rt.update(crate::desk::native_input::done);
    rt.frame(0.02);
    assert!(!feature_field_focused(&rt.state));
    assert!(!crate::features::opencode::owns_keys(&rt.state));

    assert!(crate::mobile::press(&mut rt, "phone-back"));
    rt.frame(0.02);
    assert_eq!(rt.state.phone_page(), Some(Page::Sessions));
    assert_eq!(rt.state.composer_edit().text, "keep me");
}
