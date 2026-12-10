//! Regression tests for review blockers 1-3: pre-poll client/epoch/HELLO
//! fencing, exact ACP question accessory routing on OpenCode panes, and direct
//! retained-draft focus/preedit retirement.

use phux_protocol::native_agent::{NativeCapabilities, NativeQuestion, NativeView};
use rune::accesskit::Action as Accessibility;
use rune::{Key, TextEdit};

use super::*;
use crate::desk::native_input::{Action, Bridge, done, field_focused};
use crate::desk::phone::Soft;

fn durable_endpoint_server() -> Replica {
    use phux_protocol::caps::{
        ServerCapabilities, ServerFeatureExt, ServerFeatureExt2, ServerFeatureExt2Set,
        ServerFeatureExtSet,
    };
    let capabilities = ServerCapabilities::new()
        .with_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]))
        .with_features_ext2(ServerFeatureExt2Set::with(&[
            ServerFeatureExt2::AgentSessionEndpoint,
        ]));
    Replica::with_capabilities(120, 40, 1, capabilities)
}

fn durable_fixture() -> (Replica, Runtime<Desk>, Receiver<Write>, Sender<Incoming>) {
    let replica = durable_endpoint_server();
    list_agents(&replica, &[(agent(), NATIVE)]);
    let mut desk = replica.window().with_phone(true);
    desk.settings_open = false;
    replica.show(&mut desk);
    desk.native = Some(crate::mobile::Platform::test());
    desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    desk.show(&agent(), "work");
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        crate::test_support::PHONE,
        rune::Env::new(true, SCALE),
    );
    rt.on_key = Some(Desk::key);
    let mut lanes = None;
    rt.update(|d, tx| {
        d.poll(0.25, tx);
        let oc = &mut d.features.opencode;
        assert_eq!(oc.front.as_ref(), Some(&agent()));
        lanes = Some(oc.live.plug(&agent(), URL));
    });
    let (writes, said) = lanes.expect("plugged lanes");
    rt.frame(0.25);
    crate::test_support::drive::settle_animations(&mut rt);
    let _ = replica.client.take_outbound();
    (replica, rt, writes, said)
}

pub(super) fn tap_native(rt: &mut Runtime<Desk>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("{key} must be mounted for native touch"));
    let start = rt.clock + 0.01;
    crate::mobile::touch(rt, 1, rune::TouchPhase::Started, x, y, start);
    crate::mobile::touch(rt, 1, rune::TouchPhase::Ended, x, y, start + 0.05);
    rt.frame(start + 0.06);
}

fn assert_pre_poll_rejected(
    mut mutate: impl FnMut(&Replica, &mut Runtime<Desk>),
    text: &str,
    why: &str,
) {
    let (replica, mut rt, _writes, _said) = durable_fixture();
    tap_native(&mut rt, PROMPT_KEY);
    let mut bridge = Bridge::default();
    let snap = bridge.snapshot(&rt);
    assert_eq!(snap.kind, "field");
    mutate(&replica, &mut rt);
    let len = text.encode_utf16().count();
    assert!(
        !submit(
            &mut bridge,
            &mut rt,
            &snap,
            Action::Replace {
                expected: String::new(),
                text: text.to_owned(),
                anchor: len,
                focus: len,
            },
        )
        .unwrap(),
        "{why}"
    );
    assert_eq!(bridge.snapshot(&rt).kind, "none", "{why}");
    assert!(rt.state.composer_edit().text.is_empty(), "{why}");
}

#[test]
fn blocker1_pre_poll_absent_terminal_epoch_and_hello_reject_synchronous_apply() {
    assert_pre_poll_rejected(
        |_, rt| rt.state.connection.client = None,
        "absent",
        "absent client before poll must reject synchronous apply",
    );
    assert_pre_poll_rejected(
        |replica, _| replica.client.close(),
        "closed",
        "terminal client before poll must reject synchronous apply",
    );
    assert_pre_poll_rejected(
        |replica, _| replica.replace_server(1),
        "stale epoch",
        "unobserved client connection_epoch change must reject apply",
    );
    assert_pre_poll_rejected(
        |replica, _| replica.replace_server(2),
        "stale hello",
        "unobserved HELLO server change must reject apply",
    );
}

#[test]
fn blocker2_native_accessory_routes_acp_question_on_exact_opencode_agent_only() {
    let (replica, mut rt, _writes, _said) = fixture(true, true);
    let acp_q = NativeQuestion {
        id: "acp_on_opencode".into(),
        kind: "editor".into(),
        title: "ACP Editor".into(),
        message: "Provide details".into(),
        options: vec![],
        questions: vec![],
        fields: serde_json::Value::Null,
    };
    let view = NativeView {
        activation: "act_1".into(),
        backend: "acp".into(),
        connected: true,
        capabilities: NativeCapabilities {
            questions: true.into(),
            ..Default::default()
        },
        turn_id: Some("turn_1".into()),
        provider_session_id: Some(NATIVE.into()),
        questions: vec![acp_q],
    };
    let terminal = replica.terminal.clone();
    rt.update(|d, _| {
        // Also keep an OpenCode form pending so `owns_keys` is true
        // (`Modal::FeatureField`) while `write_dock` mounts `acp_panel`.
        d.features.opencode.compose.pending.push(custom_question(
            "frm_behind_acp",
            vec![text_field("x", true, &[])],
        ));
        d.inbox
            .questions
            .views
            .insert(terminal.clone(), (agent(), view));
        d.inbox.questions.reconcile();
    });
    rt.frame(rt.clock + 0.05);
    let owner = rt
        .state
        .inbox
        .questions
        .owner(&terminal, "acp_on_opencode")
        .expect("reconciled ACP owner")
        .clone();
    let acp_key = owner.field_key("text");
    assert!(
        rt.find(&acp_key).is_some(),
        "ACP editor mounted in OpenCode dock"
    );
    assert!(rt.accessibility_action(&acp_key, Accessibility::Focus, None));
    rt.frame(rt.clock + 0.05);
    assert!(
        field_focused(&rt.state),
        "ACP editor focus must be reported even under Modal::FeatureField"
    );

    let _ = replica.client.take_outbound();
    rt.update(|d, tx| {
        d.soft(&Soft::Char('o'), tx);
        d.soft(&Soft::Char('k'), tx);
        d.soft(&Soft::Key(Key::Enter), tx);
    });
    assert_eq!(
        rt.state.inbox.questions.draft(&owner).unwrap().text("text"),
        "ok\n",
        "native accessory soft keys must edit exact ACP question on OpenCode pane"
    );
    assert!(
        replica.client.take_outbound().is_empty(),
        "never PTY fallback"
    );

    // Negative check: an ACP question on the same parent terminal bound to a
    // DIFFERENT agent session must NOT accept accessory input on `agent()`.
    let other_agent = ResourceId::local(99);
    rt.update(|d, _| {
        d.inbox.questions.views.get_mut(&terminal).unwrap().0 = other_agent;
        d.inbox.questions.reconcile();
    });
    let wrong_owner = rt
        .state
        .inbox
        .questions
        .owner(&terminal, "acp_on_opencode")
        .unwrap()
        .clone();
    rt.state
        .inbox
        .questions
        .field_mut(&wrong_owner, "text")
        .unwrap()
        .focused = true;
    rt.update(|d, tx| d.soft(&Soft::Char('z'), tx));
    assert_eq!(
        rt.state
            .inbox
            .questions
            .draft(&wrong_owner)
            .unwrap()
            .text("text"),
        "",
        "ACP question bound to a different agent must not receive input"
    );
    assert!(replica.client.take_outbound().is_empty());
}

#[test]
fn blocker3_retained_draft_focus_and_preedit_retire_without_transcript_entries() {
    let (_replica, mut rt, _writes, _said) = fixture(false, true);
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.5);
    let mut bridge = Bridge::default();
    assert!(replace(&mut bridge, &mut rt, "keep me", 7, 7).unwrap());
    let snap = bridge.snapshot(&rt);
    assert!(
        submit(
            &mut bridge,
            &mut rt,
            &snap,
            Action::Preedit {
                text: "held".into(),
                anchor: 0,
                focus: 4,
            },
        )
        .unwrap()
    );
    assert!(rt.state.composer_edit().focused && rt.state.composer_edit().is_composing());

    // Simulate reconnect (`oc.forget()`): `oc.sessions` is now EMPTY while
    // `compose.drafts` retains `"keep me"`. Its focus and preedit must retire.
    rt.update(|d, _| d.features.opencode.forget());
    rt.state.features.opencode.active = Some(NATIVE.to_owned());
    assert_eq!(rt.state.composer_edit().text, "keep me");
    assert!(
        !rt.state.composer_edit().focused && !rt.state.composer_edit().is_composing(),
        "reconnect forget must retire stale focus and preedit on retained drafts"
    );

    // A background draft NOT in `oc.sessions` that retains focus/preedit must
    // still retire via direct iteration of `compose.drafts`.
    rt.update(|d, _| {
        let prev = d.features.opencode.active.replace("ses_orphan".to_owned());
        let edit = d.composer_edit_mut();
        *edit = TextEdit::new("orphan draft");
        edit.focused = true;
        edit.ime(&rune::Ime::Preedit("tmp".into(), None, Vec::new()));
        d.features.opencode.active = prev;
    });
    assert!(
        rt.state
            .features
            .opencode
            .sessions
            .get("ses_orphan")
            .is_none()
    );
    rt.update(done);
    rt.state.features.opencode.active = Some("ses_orphan".to_owned());
    assert_eq!(rt.state.composer_edit().text, "orphan draft");
    assert!(
        !rt.state.composer_edit().focused && !rt.state.composer_edit().is_composing(),
        "draft not in transcripts must still retire focus/preedit"
    );
}
