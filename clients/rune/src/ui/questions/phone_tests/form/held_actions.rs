//! Real-input regressions for action()'s held phone and desktop branches.
//! Each control/reason/kind starts fresh; Cancel never inherits Submit's error.
use super::*;

#[derive(Clone, Copy, Debug)]
enum Held {
    Submitting,
    Disconnected,
    Unsupported,
}

const REASONS: [Held; 3] = [Held::Submitting, Held::Disconnected, Held::Unsupported];
const ACTIONS: [(&str, &str); 7] = [
    ("confirm", "yes"),
    ("select", "one"),
    ("permission", "one"),
    ("input", "submit"),
    ("editor", "submit"),
    ("ask", "submit"),
    ("form", "submit"),
];

fn write_field(rt: &mut Runtime<Desk>, id: &str) {
    let part = Widget::Field(id);
    let key = key(rt, part);
    show(rt, part, true);
    assert!(rt.accessibility_action(&key, rune::accesskit::Action::Focus, None));
    settle(rt);
    rt.ime(rune::Ime::Commit(NOTE.into()));
    settle(rt);
    assert_eq!(draft(&rt.state).text(id), NOTE);
}

/// Prepare valid responses through real handlers so an accidental Submit
/// cannot be mistaken for harmless validation of an incomplete draft.
fn ready(view: View, kind: &str) -> (Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture((view.size.0 as f32, view.size.1 as f32), kind);
    match kind {
        "input" | "editor" => write_field(&mut rt, "text"),
        "ask" => {
            activate(&mut rt, Widget::Choice("false", "one"));
            activate(&mut rt, Widget::Choice("true", "one"));
            write_field(&mut rt, "false");
        }
        "form" => {
            select(&mut rt, true);
            write_field(&mut rt, "note");
        }
        _ => {}
    }
    assert!(rt.state.inbox.questions.error.is_empty());
    assert!(rt.state.inbox.questions.pending.is_empty());
    no_input(&client);
    (client, rt)
}

fn hold(rt: &mut Runtime<Desk>, reason: Held) {
    rt.update(|d, tx| {
        let terminal = d.connection.shown.as_ref().unwrap().resource.clone();
        let questions = &mut d.inbox.questions;
        match reason {
            Held::Submitting => {
                let owner = questions.owner(&terminal, ID).unwrap().clone();
                questions.pending.insert(7, owner.clone());
                questions
                    .status
                    .insert(owner, crate::desk::questions::SUBMITTING.into());
            }
            Held::Disconnected => questions.views.get_mut(&terminal).unwrap().1.connected = false,
            Held::Unsupported => {
                questions
                    .views
                    .get_mut(&terminal)
                    .unwrap()
                    .1
                    .capabilities
                    .questions = false.into();
            }
        }
        tx.instant();
    });
    settle(rt);
    let terminal = &rt.state.connection.shown.as_ref().unwrap().resource;
    rt.state.inbox.questions.open(terminal, ID).unwrap();
    assert!(rt.state.inbox.questions.held(owner(&rt.state)));
    assert!(
        rt.state.inbox.questions.error.is_empty(),
        "holding is not an error"
    );
}

/// Text/choices/provider question must survive a disabled touch unchanged.
fn draft_state(rt: &Runtime<Desk>) -> Value {
    let draft = draft(&rt.state);
    let texts: std::collections::BTreeMap<_, _> = draft
        .texts
        .iter()
        .map(|(id, edit)| (id.clone(), edit.text.clone()))
        .collect();
    json!({"question": draft.question, "texts": texts, "choices": draft.choices})
}

fn control_node<'a>(tree: &'a Value, key: &str) -> Option<&'a Value> {
    match tree {
        Value::Object(fields) if fields.get("key").is_some_and(|value| value == key) => Some(tree),
        Value::Object(fields) => fields.values().find_map(|value| control_node(value, key)),
        Value::Array(values) => values.iter().find_map(|value| control_node(value, key)),
        _ => None,
    }
}

fn disabled_control(rt: &Runtime<Desk>, key: &str, context: &str) {
    let element = crate::ui::element(rt, key);
    assert!(
        !element.focusable,
        "{context}: disabled control is not focusable"
    );
    assert!(
        !element.focused,
        "{context}: disabled control did not take focus"
    );
    let tree = rt.accessibility_json();
    let node = control_node(&tree, key).expect("the actual disabled button");
    assert_eq!(node["role"], "button", "{context}: keep the button role");
    assert!(
        node["states"]
            .as_array()
            .unwrap()
            .iter()
            .any(|state| state == "disabled"),
        "{context}: actual accessibility state {node:?}"
    );
}

fn held_touch(view: View, kind: &str, action: &str, reason: Held, keyboard: bool) {
    let (client, mut rt) = ready(view, kind);
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = keyboard);
    hold(&mut rt, reason);
    let widget = if matches!(kind, "select" | "permission") && action != "cancel" {
        Widget::Option(action)
    } else {
        Widget::Action(action)
    };
    let key = key(&rt, widget);
    let context = format!("{} {kind} {action} {reason:?}", view.name);
    show(&mut rt, widget, true);
    let before = crate::ui::element(&rt, &key);
    let draft = draft_state(&rt);
    let pending = rt.state.inbox.questions.pending.clone();
    let status = rt.state.inbox.questions.status.clone();
    let error = rt.state.inbox.questions.error.clone();
    touch(&mut rt, &key, TouchPhase::Ended);
    // Check wire/state invariants before the error equality that is known red
    // on the old product. No callback is invoked directly.
    no_input(&client);
    assert_eq!(rt.state.inbox.questions.pending, pending, "{context}");
    assert_eq!(rt.state.inbox.questions.status, status, "{context}");
    assert_eq!(
        draft_state(&rt),
        draft,
        "{context}: draft/provider unchanged"
    );
    assert!(rt.state.inbox.open, "{context}: request remains open");
    assert_eq!(
        rt.state.phone.as_ref().unwrap().keyboard,
        keyboard,
        "{context}"
    );
    assert!(
        !before.focusable && !before.focused,
        "{context}: initial disabled focus state"
    );
    disabled_control(&rt, &key, &context);
    assert_eq!(
        rt.state.inbox.questions.error, error,
        "{context}: a disabled finished touch must not run the action handler"
    );
}

#[test]
fn phone_held_acp_response_actions_ignore_finished_touches() {
    for view in [PHONES[0], PHONES[1]] {
        for (kind, action) in ACTIONS {
            for reason in REASONS {
                for keyboard in [false, true] {
                    held_touch(view, kind, action, reason, keyboard);
                }
            }
        }
    }
}

#[test]
fn phone_held_acp_cancel_ignores_finished_touches_independently() {
    for view in [PHONES[0], PHONES[1]] {
        for (kind, _) in ACTIONS {
            for reason in REASONS {
                for keyboard in [false, true] {
                    held_touch(view, kind, "cancel", reason, keyboard);
                }
            }
        }
    }
}

fn desktop() -> (Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = ready(PHONES[0], "input");
    rt.set_viewport((1100.0, 720.0), 1.0);
    rt.update(|d, tx| {
        d.phone = None;
        d.native = None;
        tx.instant();
    });
    settle(&mut rt);
    let _ = client.take_outbound();
    (client, rt)
}

fn held_desktop_action(action: &str, reason: Held) {
    let (client, mut rt) = desktop();
    hold(&mut rt, reason);
    let widget = Widget::Action(action);
    let key = key(&rt, widget);
    show(&mut rt, widget, false);
    let _ = client.take_outbound();
    let draft = draft_state(&rt);
    let pending = rt.state.inbox.questions.pending.clone();
    let status = rt.state.inbox.questions.status.clone();
    let error = rt.state.inbox.questions.error.clone();
    let context = format!("desktop {action} {reason:?}");
    let unchanged = |rt: &Runtime<Desk>, stage: &str| {
        assert!(
            client.take_outbound().is_empty(),
            "{context} {stage}: no frames"
        );
        assert_eq!(draft_state(rt), draft, "{context} {stage}");
        assert_eq!(
            rt.state.inbox.questions.pending, pending,
            "{context} {stage}"
        );
        assert_eq!(rt.state.inbox.questions.status, status, "{context} {stage}");
        assert_eq!(
            rt.state.inbox.questions.error, error,
            "{context} {stage}: disabled actions must not call answer_question"
        );
        assert!(rt.state.inbox.open, "{context} {stage}");
        disabled_control(rt, &key, &context);
    };
    unchanged(&rt, "initial");
    let (x, y) = rt.find(&key).expect("the actual desktop button");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    settle(&mut rt);
    unchanged(&rt, "pointer down");
    rt.pointer_up(x, y);
    settle(&mut rt);
    unchanged(&rt, "pointer up");
    rt.touch(1, TouchPhase::Started, x, y, 0.1);
    settle(&mut rt);
    unchanged(&rt, "touch down");
    rt.touch(1, TouchPhase::Cancelled, x, y, 0.15);
    settle(&mut rt);
    unchanged(&rt, "cancelled touch");
    rt.touch(2, TouchPhase::Started, x, y, 0.2);
    rt.touch(2, TouchPhase::Ended, x, y, 0.25);
    settle(&mut rt);
    unchanged(&rt, "finished touch");
    rt.accessibility_action(&key, rune::accesskit::Action::Click, None);
    settle(&mut rt);
    unchanged(&rt, "accessibility click");
    rt.accessibility_action(&key, rune::accesskit::Action::Focus, None);
    settle(&mut rt);
    unchanged(&rt, "accessibility focus");
}

#[test]
fn desktop_held_acp_submit_is_inert() {
    for reason in REASONS {
        held_desktop_action("submit", reason);
    }
}

#[test]
fn desktop_held_acp_cancel_is_inert_independently() {
    for reason in REASONS {
        held_desktop_action("cancel", reason);
    }
}

/// Publish the same controlled question to the embedded runtime, not just its
/// UI cache, so the available-action check crosses the real admission gate.
fn publish(client: &Client, rt: &Runtime<Desk>) {
    use phux_client_runtime::control::ControlPlane;
    use phux_protocol::BootstrapStreamProfile;
    use phux_protocol::ids::{ResourceKind, SessionId, WindowId};
    use phux_protocol::wire::frame::CommandValue;
    use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};
    use phux_wire_fixtures::{BootstrapOptions, bootstrap_frames_with, command_value};

    let terminal = owner(&rt.state).terminal().clone();
    let (session, view) = &rt.state.inbox.questions.views[&terminal];
    let window = WindowId::new(1);
    let snapshot = SessionSnapshot::new(SessionId::new(1), window, terminal.clone())
        .with_sessions(vec![SessionInfo::new(SessionId::new(1), "budget")])
        .with_windows(vec![WindowInfo::new(window, SessionId::new(1), "shell")])
        .with_resources(vec![
            ResourceInfo::new(terminal.clone(), window, 120, 40),
            ResourceInfo::resource(session.clone(), ResourceKind::AgentSession)
                .with_parent(Some(terminal)),
        ]);
    client.with_control(ControlPlane::watch_agent_sessions);
    let request = client.with_control(ControlPlane::refresh_topology).unwrap();
    client
        .feed(command_value(request, CommandValue::State(snapshot)))
        .unwrap();
    let data = json!({"schema": "phux.native-agent/v1", "update": {"type": "view", "view": view}});
    let payload = format!("{{\"seq\":1,\"ts_ms\":1,\"type\":\"provider_raw\",\"data\":{data}}}\n");
    for frame in bootstrap_frames_with(
        session,
        [7, 7],
        [0, 0],
        payload.as_bytes(),
        BootstrapOptions {
            profile: BootstrapStreamProfile::AgentEventsJsonlV1,
            base_seq: 1,
            ..Default::default()
        },
    ) {
        client.feed(frame).unwrap();
    }
    assert_eq!(
        client.engine().unwrap().native_agent_view(session).as_ref(),
        Some(view)
    );
    let _ = client.take_outbound();
}

#[test]
fn desktop_available_acp_submit_and_cancel_send_one_native_answer() {
    use phux_protocol::caps::{ServerCapabilities, ServerFeatureExt, ServerFeatureExtSet};
    use phux_protocol::native_agent::{NativeIntent, NativeRequest};
    use phux_protocol::wire::frame::{Command, FrameKind};

    for action in ["submit", "cancel"] {
        let (_, mut rt) = desktop();
        let replica = crate::test_support::terminal::Replica::with_capabilities(
            120,
            40,
            1,
            ServerCapabilities::new()
                .with_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::NativeAgent])),
        );
        let client = replica.client.clone();
        rt.update(|d, _| {
            d.connection.client = Some(client.clone());
            d.connection
                .seed_view_sources(vec![1; 16], &replica.sources);
            d.connection.shown.as_mut().unwrap().view = Some(replica.views[0]);
        });
        settle(&mut rt);
        publish(&client, &rt);
        let widget = Widget::Action(action);
        show(&mut rt, widget, false);
        let _ = client.take_outbound();
        let (x, y) = rt.find(&key(&rt, widget)).unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.inbox.questions.pending.is_empty());
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert!(
            rt.state.inbox.questions.error.is_empty(),
            "{action}: {:?}",
            rt.state.inbox.questions.error
        );
        assert_eq!(rt.state.inbox.questions.pending.len(), 1);
        assert_eq!(rt.state.inbox.questions.status.len(), 1);
        let frames = client.take_outbound();
        assert_eq!(frames.len(), 1);
        let FrameKind::Command {
            command: Command::NativeAgent { request },
            ..
        } = FrameKind::decode(&frames[0]).unwrap().0
        else {
            panic!("available {action} must send only a native answer");
        };
        let NativeRequest::Command {
            agent_session_id,
            command,
        } = request.request()
        else {
            panic!("available {action} must send a native command");
        };
        assert_eq!(agent_session_id, &ResourceId::local(7));
        assert_eq!(command.activation, "phone");
        let expected = if action == "cancel" {
            json!({"cancelled": true})
        } else {
            json!({"text": NOTE})
        };
        assert_eq!(
            command.intent,
            NativeIntent::Answer {
                question_id: ID.into(),
                response: expected,
            }
        );
    }
}
