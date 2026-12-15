use std::sync::mpsc::{Receiver, Sender};

use opencode_kit::client::{Incoming, Write};
use opencode_kit::model::{Field, FieldKind, FieldOption, Pending};
use phux_client_runtime::control::ControlPlane;
use phux_config_core::labs::OPENCODE_TIMELINE;
use phux_protocol::caps::{ServerCapabilities, ServerFeatureExt2, ServerFeatureExt2Set};
use phux_protocol::ids::{ResourceId, ResourceKind, SessionId, WindowId};
use phux_protocol::wire::frame::CommandValue;
use phux_protocol::wire::info::{
    AgentFacet, ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo,
};
use rune::accesskit::Action as Accessibility;
use rune::{El, Runtime, col, el};
use serde_json::json;
use session_view::dock;

use super::*;
use crate::desk::native_input::{
    Action, Bridge, Operation, Snapshot, editing, feature_field_focused, field_focused,
};
use crate::test_support::{PHONE, SCALE, SIZE, terminal::Replica};

mod lifecycle;
mod navigation;
mod recovery_control;
mod review_blockers;
mod review_blockers_forms;

const NATIVE: &str = "ses_native_input";
const URL: &str = "http://127.0.0.1:9";

fn agent() -> ResourceId {
    ResourceId::local(40)
}

fn endpoint_server() -> Replica {
    let capabilities = ServerCapabilities::new().with_features_ext2(ServerFeatureExt2Set::with(&[
        ServerFeatureExt2::AgentSessionEndpoint,
    ]));
    Replica::with_capabilities(120, 40, 1, capabilities)
}

fn list_agents(replica: &Replica, agents: &[(ResourceId, &str)]) {
    use phux_wire_fixtures::command_value;
    let window = WindowId::new(1);
    let session = SessionId::new(1);
    let mut resources = vec![
        ResourceInfo::new(replica.terminal.clone(), window, 120, 40).with_session(Some(session)),
    ];
    for (id, native) in agents {
        let facet =
            AgentFacet::new("opencode", "working").with_native_id(Some((*native).to_owned()));
        resources.push(
            ResourceInfo::resource(id.clone(), ResourceKind::AgentSession)
                .with_session(Some(session))
                .with_title(Some("OpenCode native input".to_owned()))
                .with_parent(Some(replica.terminal.clone()))
                .with_agent(Some(facet)),
        );
    }
    let snapshot = SessionSnapshot::new(session, window, replica.terminal.clone())
        .with_sessions(vec![SessionInfo::new(session, "work")])
        .with_windows(vec![WindowInfo::new(window, session, "shell")])
        .with_resources(resources);
    let request = replica
        .client
        .with_control(ControlPlane::refresh_topology)
        .expect("topology request");
    replica
        .client
        .feed(command_value(request, CommandValue::State(snapshot)))
        .expect("topology snapshot");
}

/// Isolate the upstream controls in field-contract tests. The phone case
/// below instead mounts the same stage and keyboard dock as the app.
fn dock_view(desk: &Desk, _cx: &mut rune::Cx<Desk>) -> El {
    let p = &*session_view::palette::pal(true);
    let dock_el = (desk.features.opencode.front.is_some()
        && desk.features.opencode.active.is_some())
    .then(|| session_view::composer::dock(desk, p));
    let idle = el().key(IDLE_FIELD_FOCUS).focusable(true).role("group");
    col()
        .key("native-opencode-test")
        .w_full()
        .h_full()
        .children(dock_el)
        .child(idle)
}

fn fixture(
    phone: bool,
    native: bool,
) -> (Replica, Runtime<Desk>, Receiver<Write>, Sender<Incoming>) {
    let replica = endpoint_server();
    list_agents(&replica, &[(agent(), NATIVE)]);
    let mut desk = replica.window().with_phone(phone);
    desk.settings_open = false;
    replica.show(&mut desk);
    if native {
        desk.native = Some(crate::mobile::Platform::test());
    }
    desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    desk.show(&agent(), "work");
    let view: fn(&Desk, &mut rune::Cx<Desk>) -> El =
        if phone { crate::ui::view } else { dock_view };
    let size = if phone { PHONE } else { SIZE };
    let mut rt = crate::test_support::runtime(desk, view, size, rune::Env::new(true, SCALE));
    rt.on_key = Some(Desk::key);
    let mut lanes = None;
    rt.update(|d, tx| {
        d.poll(0.25, tx);
        let oc = &mut d.features.opencode;
        assert_eq!(oc.front.as_ref(), Some(&agent()));
        lanes = Some(oc.live.plug(&agent(), URL));
    });
    let (writes, said) = lanes.expect("plugged lanes");
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    rt.frame(0.25);
    if phone {
        crate::test_support::drive::settle_animations(&mut rt);
    }
    let _ = replica.client.take_outbound();
    (replica, rt, writes, said)
}

fn write_kind(write: &Write) -> &'static str {
    match write {
        Write::Send { .. } => "send",
        Write::Interrupt(_) => "interrupt",
        Write::Tracked { write, .. } => write_kind(write),
        Write::Permission { .. } => "permission",
        Write::Form { .. } => "form",
        Write::CancelForm { .. } => "cancel_form",
        _ => "other",
    }
}

fn submit(
    bridge: &mut Bridge,
    rt: &mut Runtime<Desk>,
    snap: &Snapshot,
    action: Action,
) -> Result<bool, String> {
    bridge.apply(
        rt,
        Operation {
            token: snap.token,
            revision: snap.revision,
            action,
        },
    )
}

fn replace(
    bridge: &mut Bridge,
    rt: &mut Runtime<Desk>,
    text: &str,
    anchor: usize,
    focus: usize,
) -> Result<bool, String> {
    let snap = bridge.snapshot(rt);
    submit(
        bridge,
        rt,
        &snap,
        Action::Replace {
            expected: snap.text.clone(),
            text: text.to_owned(),
            anchor,
            focus,
        },
    )
}

fn press(rt: &mut Runtime<Desk>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("{key} must be mounted"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(rt.clock + 0.05);
}

/// Folds (or opens) question `form`'s Classic dock, as its header's
/// minimize button does.
fn minimize(desk: &mut Desk, form: &str, minimized: bool) {
    use dock::question::{Event, step};
    let state = &mut desk.dock_mut().state;
    step(state, Event::Ensure { form, focus: 0 });
    step(
        state,
        Event::Fold {
            classic: true,
            minimized,
        },
    );
}

fn custom_question(id: &str, fields: Vec<Field>) -> Pending {
    Pending::Form {
        id: id.to_owned(),
        session: NATIVE.to_owned(),
        directory: None,
        title: "Question".to_owned(),
        fields,
        secret: None,
    }
}

fn text_field(key: &str, custom: bool, options: &[&str]) -> Field {
    Field {
        key: key.to_owned(),
        title: format!("Answer {key}"),
        description: String::new(),
        kind: FieldKind::Text,
        options: options
            .iter()
            .map(|opt| FieldOption {
                value: (*opt).to_owned(),
                label: (*opt).to_owned(),
                description: String::new(),
            })
            .collect(),
        custom,
        required: true,
        min_items: None,
        max_items: None,
    }
}

fn permission(id: &str) -> Pending {
    Pending::Permission {
        id: id.to_owned(),
        session: NATIVE.to_owned(),
        action: "bash".to_owned(),
        resources: vec!["rm -rf target".to_owned()],
        message: "Run rm -rf target".to_owned(),
        input: Vec::new(),
        can_save: true,
        required: false,
    }
}

fn send_enter(bridge: &mut Bridge, rt: &mut Runtime<Desk>) -> bool {
    let snap = bridge.snapshot(rt);
    submit(
        bridge,
        rt,
        &snap,
        Action::Key {
            name: "Enter".into(),
            ctrl: false,
            alt: false,
            shift: false,
            command: false,
        },
    )
    .unwrap()
}

#[test]
fn prompt_binds_synchronously_return_inserts_newline_and_explicit_send_admits() {
    let (replica, mut rt, writes, _said) = fixture(false, true);
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.5);

    let mut bridge = Bridge::default();
    let snap = bridge.snapshot(&rt);
    assert_eq!(
        (snap.kind, snap.multiline, snap.wanted, snap.label),
        ("field", true, true, Some("OpenCode prompt"))
    );
    assert!(editing(&rt.state) && field_focused(&rt.state) && feature_field_focused(&rt.state));

    // Seed a failed-prompt notice to verify composer_on_change runs.
    rt.state
        .features
        .opencode
        .compose
        .note
        .insert(NATIVE.to_owned(), "old error".to_owned());

    // Synchronous UTF-16 Replace edits session-view's own TextEdit directly.
    assert!(replace(&mut bridge, &mut rt, "hello 🦀", 8, 8).unwrap());
    assert_eq!(rt.state.composer_edit().text, "hello 🦀");
    assert!(!rt.state.features.opencode.compose.note.contains_key(NATIVE));

    // Return via native Action::Key and Replace inserts a newline, never sends.
    assert!(send_enter(&mut bridge, &mut rt));
    assert_eq!(rt.state.composer_edit().text, "hello 🦀\n");
    assert!(replace(&mut bridge, &mut rt, "hello 🦀\nline two", 17, 17).unwrap());
    assert_eq!(rt.state.composer_edit().text, "hello 🦀\nline two");
    assert!(writes.try_iter().next().is_none(), "Return never sends");
    assert!(replica.client.take_outbound().is_empty(), "never terminal");

    // Explicit Send button owns prompt admission.
    rt.frame(0.6);
    press(&mut rt, "submit");
    let sent: Vec<Write> = writes.try_iter().collect();
    let kinds: Vec<_> = sent.iter().map(write_kind).collect();
    assert!(
        matches!(sent.as_slice(), [Write::Send { session, prompt }] if session == NATIVE && prompt.text == "hello 🦀\nline two"),
        "explicit Send admits the multiline prompt: {kinds:?}"
    );
    assert!(rt.state.composer_edit().text.is_empty());
    assert!(replica.client.take_outbound().is_empty());
}

#[test]
fn question_custom_input_edits_dock_text_and_activates_custom_answer() {
    let (replica, mut rt, writes, _said) = fixture(false, true);
    let form = custom_question("frm_custom", vec![text_field("why", true, &["A", "B"])]);
    rt.update(|d, _| {
        d.features.opencode.compose.pending.push(form);
        // Pre-select preset A so we prove typing clears single-select picks.
        d.dock_mut()
            .picks
            .insert("frm_custom/why".to_owned(), vec!["A".to_owned()]);
    });
    rt.frame(0.5);
    assert!(rt.accessibility_action(QUESTION_INPUT_KEY, Accessibility::Focus, None));
    rt.frame(0.6);

    let mut bridge = Bridge::default();
    let snap = bridge.snapshot(&rt);
    assert_eq!(snap.kind, "field");
    assert!(snap.multiline);
    assert!(snap.wanted);
    assert_eq!(snap.label, Some("OpenCode answer"));
    assert!(field_focused(&rt.state));
    assert!(feature_field_focused(&rt.state));

    // Preedit must NOT prematurely clear the preset pick or activate custom.
    assert!(
        submit(
            &mut bridge,
            &mut rt,
            &snap,
            Action::Preedit {
                text: "日本".into(),
                anchor: 0,
                focus: 2,
            },
        )
        .unwrap()
    );
    assert!(
        !rt.state.dock().custom_on("frm_custom/why"),
        "uncommitted preedit must not promote custom answer"
    );
    assert_eq!(
        rt.state.dock().picks.get("frm_custom/why"),
        Some(&vec!["A".to_owned()])
    );

    // Committing text via Replace updates dock.typed and activates custom.
    assert!(replace(&mut bridge, &mut rt, "custom line 1", 13, 13).unwrap());
    assert!(rt.state.dock().custom_on("frm_custom/why"));
    assert!(!rt.state.dock().picks.contains_key("frm_custom/why"));

    // Plain Return inserts newline in q-input, never submits form.
    assert!(send_enter(&mut bridge, &mut rt));
    assert_eq!(
        rt.state.dock().typed["frm_custom/why"].text,
        "custom line 1\n"
    );
    assert!(writes.try_iter().next().is_none(), "Return never submits");

    // Explicit Submit button sends the typed custom answer.
    rt.frame(0.7);
    press(&mut rt, "q-next");
    let sent: Vec<Write> = writes.try_iter().collect();
    match sent.as_slice() {
        [Write::Form { form, answer, .. }] if form == "frm_custom" => {
            assert_eq!(answer["why"], json!("custom line 1"));
        }
        other => {
            let kinds: Vec<_> = other.iter().map(write_kind).collect();
            panic!("expected Write::Form with custom answer, got {kinds:?}");
        }
    }
    assert!(replica.client.take_outbound().is_empty());
}

#[test]
fn permission_dock_never_focuses_keyboard_never_approves_on_return_or_space_and_rejects_stale_prompt()
 {
    let (replica, mut rt, writes, _said) = fixture(false, true);
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(0.5);
    let mut bridge = Bridge::default();
    let prompt_snap = bridge.snapshot(&rt);
    assert_eq!(prompt_snap.kind, "field");

    // Permission arrives and replaces the composer.
    rt.update(|d, tx| {
        d.features
            .opencode
            .compose
            .pending
            .push(permission("per_1"));
        dock::permission::sync(d);
        dock::morph(d, tx);
        tx.focus(dock::permission::PERMISSION_FOCUS, true);
    });
    rt.frame(0.6);

    assert!(
        !field_focused(&rt.state),
        "permission dock is not a text field"
    );
    assert!(
        !feature_field_focused(&rt.state),
        "helper must not treat permission-only dock as a keyboard field"
    );
    let perm_snap = bridge.snapshot(&rt);
    assert_eq!(perm_snap.kind, "none");
    assert!(!perm_snap.wanted);

    // Stale Return/Space from the earlier prompt token must be rejected.
    for action in [
        Action::Key {
            name: "Enter".into(),
            ctrl: false,
            alt: false,
            shift: false,
            command: false,
        },
        Action::Key {
            name: " ".into(),
            ctrl: false,
            alt: false,
            shift: false,
            command: false,
        },
        Action::Text { text: " ".into() },
    ] {
        assert!(!submit(&mut bridge, &mut rt, &prompt_snap, action).unwrap());
    }
    assert!(writes.try_iter().next().is_none(), "never approved");
    assert!(replica.client.take_outbound().is_empty(), "never terminal");

    // Fresh Return/Space on permission dock's snapshot is also rejected.
    assert!(
        !submit(
            &mut bridge,
            &mut rt,
            &perm_snap,
            Action::Key {
                name: "Enter".into(),
                ctrl: false,
                alt: false,
                shift: false,
                command: false,
            },
        )
        .unwrap()
    );
    assert!(writes.try_iter().next().is_none());
    assert!(replica.client.take_outbound().is_empty());
}
