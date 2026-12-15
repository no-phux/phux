//! Writing from the pane in front: the composer sends, stops and says how
//! a prompt went; the docks answer OpenCode; a pane without the endpoint
//! writes nothing; and nothing typed reaches a terminal.

use std::sync::mpsc::{Receiver, Sender};

use opencode_kit::client::{Incoming, Write};
use opencode_kit::wire_error::{WireError, WireKind};
use rune::{Key, KeyEvent, Mods};
use serde_json::json;
use session_view::composer::ComposerHost as _;
use session_view::dock::DockHost as _;

use super::*;

/// What the test holds of the pane's connection.
pub(super) struct Lanes {
    writes: Receiver<Write>,
    said: Sender<Incoming>,
}

impl Lanes {
    pub(super) fn taken(&self) -> Vec<Write> {
        self.writes.try_iter().collect()
    }

    pub(super) fn say(&self, rt: &mut Runtime<Desk>, m: Incoming) {
        self.enqueue(m);
        settle(rt);
    }

    pub(super) fn enqueue(&self, m: Incoming) {
        self.said.send(m).unwrap();
    }

    pub(super) fn event(&self, rt: &mut Runtime<Desk>, ty: &str, data: serde_json::Value) {
        let ty = ty.to_owned();
        self.say(rt, Incoming::Event { ty, data });
    }
}

/// The fixture timeline in front, its pane given an endpoint whose lanes
/// the test holds.
pub(super) fn writing(dark: bool) -> (Replica, Runtime<Desk>, Lanes) {
    let (replica, mut rt) = timeline(dark);
    let (writes, said) = rt
        .state
        .features
        .opencode
        .live
        .plug(&agent(), "http://127.0.0.1:9");
    settle(&mut rt);
    (replica, rt, Lanes { writes, said })
}

pub(super) fn press(rt: &mut Runtime<Desk>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} is drawn"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

pub(super) fn key(rt: &mut Runtime<Desk>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    settle(rt);
}

pub(super) fn type_text(rt: &mut Runtime<Desk>, words: &str) {
    for c in words.chars() {
        key(rt, Key::Text(c.to_string()), Mods::default());
    }
}

/// ⌘ on a Mac, Ctrl elsewhere.
fn chord() -> Mods {
    Mods {
        cmd: cfg!(target_os = "macos"),
        ctrl: !cfg!(target_os = "macos"),
        ..Mods::default()
    }
}

fn sent(write: &Write) -> Option<(&str, &str)> {
    match write {
        Write::Send { session, prompt } => Some((session.as_str(), prompt.text.as_str())),
        _ => None,
    }
}

pub(super) fn prompt_id(write: &Write) -> String {
    match write {
        Write::Send { prompt, .. } => prompt.id.clone().expect("an id to tell it by"),
        other => panic!("not a prompt: {}", shape(other)),
    }
}

/// The session a write stops: Stop goes as a tracked interrupt.
pub(super) fn stops(write: &Write) -> Option<&str> {
    match write {
        Write::Tracked { write, .. } => match &**write {
            Write::Interrupt(session) => Some(session),
            _ => None,
        },
        _ => None,
    }
}

/// A write's kind and target, for a failure's message.
fn shape(write: &Write) -> String {
    match write {
        Write::Tracked { write, .. } => shape(write),
        Write::Send { session, .. } => format!("send {session}"),
        Write::Interrupt(session) => format!("interrupt {session}"),
        Write::Permission {
            request, decision, ..
        } => format!("permission {request} {decision}"),
        Write::Form { form, .. } => format!("form {form}"),
        Write::CancelForm { form, .. } => format!("cancel {form}"),
        _ => "another write".to_owned(),
    }
}

fn shapes(writes: &[Write]) -> String {
    writes.iter().map(shape).collect::<Vec<_>>().join(", ")
}

fn draft(rt: &Runtime<Desk>) -> String {
    rt.state.composer_edit().text.clone()
}

pub(super) fn refused(status: u16, path: &str) -> WireError {
    WireError {
        method: "POST",
        path: path.to_owned(),
        kind: WireKind::Status {
            status,
            tag: None,
            message: None,
        },
    }
}

fn permission(id: &str) -> serde_json::Value {
    json!({
        "id": id,
        "sessionID": NATIVE,
        "action": "bash",
        "resources": ["rm -rf target"],
        "message": "Run rm -rf target",
    })
}

fn question() -> Incoming {
    let form = opencode_kit::model::Pending::Form {
        id: "frm_1".to_owned(),
        session: NATIVE.to_owned(),
        directory: None,
        secret: None,
        title: "Which crate?".to_owned(),
        fields: vec![opencode_kit::model::Field {
            key: "crate".to_owned(),
            title: "Which crate should move first?".to_owned(),
            description: String::new(),
            kind: opencode_kit::model::FieldKind::Text,
            options: ["session-view", "opencode-kit"]
                .map(|o| opencode_kit::model::FieldOption {
                    value: o.to_owned(),
                    label: o.to_owned(),
                    description: String::new(),
                })
                .to_vec(),
            custom: false,
            required: true,
            min_items: None,
            max_items: None,
        }],
    };
    Incoming::Pending {
        session: NATIVE.to_owned(),
        directory: None,
        epoch: 0,
        permissions: Ok(Vec::new()),
        forms: Ok(vec![form]),
    }
}

#[test]
fn a_pane_without_the_endpoint_draws_no_composer_and_writes_nothing() {
    let (_replica, mut rt) = timeline(true);
    assert!(rt.find("prompt").is_none(), "no composer");
    assert!(texts(&rt).contains("read-only"));
    rt.update(|d, tx| {
        *d.composer_edit_mut() = rune::TextEdit::new("never sent");
        d.composer_send(tx);
        d.composer_stop(tx);
    });
    assert!(rt.state.features.opencode.compose.outgoing.is_empty());
    assert!(!crate::features::opencode::owns_keys(&rt.state));
}

#[test]
fn a_prompt_typed_in_the_composer_is_sent_and_reaches_no_terminal() {
    let (replica, mut rt, lanes) = writing(true);
    assert!(!texts(&rt).contains("read-only"), "{}", texts(&rt));
    let _ = replica.client.take_outbound();
    press(&mut rt, "prompt");
    assert!(rt.state.composer_edit().focused);
    assert!(crate::features::opencode::owns_keys(&rt.state));
    assert!(rt.state.modal().is_some(), "the keyboard is the pane's");
    type_text(&mut rt, "hi there");
    rt.paste(" and more");
    settle(&mut rt);
    assert_eq!(draft(&rt), "hi there and more");
    crate::test_support::no_terminal_input(&rt.state);
    assert!(
        replica.client.take_outbound().is_empty(),
        "typing sent nothing to the server"
    );

    key(&mut rt, Key::Enter, Mods::default());
    let writes = lanes.taken();
    assert_eq!(
        writes.iter().filter_map(sent).collect::<Vec<_>>(),
        [(NATIVE, "hi there and more")]
    );
    assert_eq!(draft(&rt), "", "the field empties");
    assert!(texts(&rt).contains("Sending…"));

    let id = prompt_id(&writes[0]);
    lanes.say(
        &mut rt,
        Incoming::PromptAccepted {
            session: NATIVE.to_owned(),
            id,
        },
    );
    assert!(!texts(&rt).contains("Sending…"));
    assert!(rt.state.features.opencode.compose.outgoing.is_empty());
}

#[test]
fn a_prompt_sent_while_a_turn_runs_says_it_is_queued_until_delivered() {
    let (_replica, mut rt, lanes) = writing(true);
    rt.update(|d, tx| {
        *d.composer_edit_mut() = rune::TextEdit::new("next, the docks");
        d.composer_send(tx);
    });
    let id = prompt_id(&lanes.taken()[0]);
    lanes.event(
        &mut rt,
        "session.inbox.enqueued",
        json!({ "sessionID": NATIVE, "inboxID": id }),
    );
    lanes.say(
        &mut rt,
        Incoming::PromptAccepted {
            session: NATIVE.to_owned(),
            id: id.clone(),
        },
    );
    assert!(texts(&rt).contains("Queued"), "{}", texts(&rt));
    lanes.event(
        &mut rt,
        "session.inbox.delivered",
        json!({ "sessionID": NATIVE, "inboxID": id }),
    );
    assert!(!texts(&rt).contains("Queued"));
}

#[test]
fn a_refused_prompt_says_why_and_its_words_come_back() {
    let (_replica, mut rt, lanes) = writing(false);
    rt.update(|d, tx| {
        *d.composer_edit_mut() = rune::TextEdit::new("try this");
        d.composer_send(tx);
    });
    let id = prompt_id(&lanes.taken()[0]);
    let error = refused(400, &format!("/api/session/{NATIVE}/prompt"));
    lanes.say(
        &mut rt,
        Incoming::SendFailed {
            session: NATIVE.to_owned(),
            id,
            error,
        },
    );
    assert_eq!(draft(&rt), "try this");
    let text = texts(&rt);
    assert!(text.contains("Not sent:"), "{text}");
    assert!(stays_open(&rt), "a failed write never stops the pane");
    // Typing again clears what the failure said.
    press(&mut rt, "prompt");
    type_text(&mut rt, "!");
    assert!(!texts(&rt).contains("Not sent:"));
}

fn stays_open(rt: &Runtime<Desk>) -> bool {
    matches!(
        rt.state.features.opencode.live.seen(&agent()),
        Some(super::super::super::live::Seen::Open(_))
    )
}

#[test]
fn stop_interrupts_the_running_turn_once() {
    let (_replica, mut rt, lanes) = writing(true);
    rt.update(Desk::composer_stop);
    let writes = lanes.taken();
    assert!(
        matches!(writes.as_slice(), [stop] if stops(stop) == Some(NATIVE)),
        "{}",
        shapes(&writes)
    );
    assert!(rt.state.features.opencode.compose.stopping(NATIVE));
    lanes.say(
        &mut rt,
        Incoming::InterruptAcknowledged {
            session: NATIVE.to_owned(),
            attempt: 0,
            interrupted: true,
        },
    );
    assert!(!rt.state.features.opencode.compose.stopping(NATIVE));
    // A Stop OpenCode turned away says so, and the pane stays.
    rt.update(Desk::composer_stop);
    let ticket = match lanes.taken().as_slice() {
        [Write::Tracked { ticket, .. }] => ticket.clone(),
        other => panic!("not one tracked Stop: {}", shapes(other)),
    };
    let path = format!("/api/session/{NATIVE}/interrupt?resume=true");
    lanes.say(
        &mut rt,
        Incoming::Settled {
            ticket,
            result: Err(refused(500, &path)),
        },
    );
    assert!(texts(&rt).contains("OpenCode didn't stop the run"));
    assert!(stays_open(&rt));
}

#[test]
fn a_permission_is_approved_only_by_a_press_or_the_chord() {
    let (replica, mut rt, lanes) = writing(true);
    lanes.event(&mut rt, "permission.asked", permission("per_1"));
    assert!(rt.find("perm-once").is_some(), "the dock shows");
    assert!(crate::features::opencode::owns_keys(&rt.state));
    assert!(rt.state.modal().is_some(), "the keyboard is the pane's");
    let _ = replica.client.take_outbound();

    // The dock takes the keyboard on its card. Return and Space there, a
    // held chord, and Return on its own never approve.
    let on = rt.elements().into_iter().find(|e| e.focused);
    assert_eq!(on.and_then(|e| e.key).as_deref(), Some("permission-card"));
    key(&mut rt, Key::Enter, Mods::default());
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    rt.repeat_key(KeyEvent {
        key: Key::Enter,
        mods: chord(),
    });
    settle(&mut rt);
    assert!(lanes.taken().is_empty(), "a plain or held key approved");
    crate::test_support::no_terminal_input(&rt.state);
    assert!(replica.client.take_outbound().is_empty());

    key(&mut rt, Key::Enter, chord());
    let writes = lanes.taken();
    assert!(
        matches!(
            writes.as_slice(),
            [Write::Permission { session, request, decision }]
                if session == NATIVE && request == "per_1" && decision == "once"
        ),
        "{}",
        shapes(&writes)
    );
    assert!(rt.state.dock_busy("per_1"), "its buttons wait for OpenCode");
    lanes.event(
        &mut rt,
        "permission.replied",
        json!({ "requestID": "per_1" }),
    );
    assert!(rt.find("perm-once").is_none(), "settled");
    assert!(rt.find("prompt").is_some(), "the composer is back");
}

#[test]
fn deny_is_a_press_and_a_settled_request_leaves_the_pane_open() {
    let (_replica, mut rt, lanes) = writing(true);
    lanes.event(&mut rt, "permission.asked", permission("per_2"));
    press(&mut rt, "perm-deny");
    let writes = lanes.taken();
    assert!(
        matches!(writes.as_slice(), [Write::Permission { decision, .. }] if decision == "reject"),
        "{}",
        shapes(&writes)
    );
    // Answered elsewhere first: OpenCode no longer has it.
    let path = format!("/api/session/{NATIVE}/permission/per_2/reply");
    lanes.say(&mut rt, Incoming::Failed(refused(404, &path)));
    assert!(stays_open(&rt));
    assert!(rt.find("perm-deny").is_none());
    assert!(texts(&rt).contains("it no longer has that request"));
}

#[test]
fn a_question_is_answered_through_opencode() {
    let (replica, mut rt, lanes) = writing(true);
    lanes.say(&mut rt, question());
    assert!(
        texts(&rt).contains("Which crate should move first?"),
        "{}",
        texts(&rt)
    );
    let _ = replica.client.take_outbound();
    press(&mut rt, "q-opt-1");
    press(&mut rt, "q-next");
    let writes = lanes.taken();
    let answer = match writes.as_slice() {
        [Write::Form { form, answer, .. }] if form == "frm_1" => answer.clone(),
        other => panic!("{}", shapes(other)),
    };
    assert_eq!(answer["crate"], "opencode-kit");
    crate::test_support::no_terminal_input(&rt.state);
    assert!(replica.client.take_outbound().is_empty());
    lanes.event(&mut rt, "form.replied", json!({ "id": "frm_1" }));
    assert!(rt.find("q-next").is_none());
}

#[test]
fn a_question_is_dismissed_through_opencode() {
    let (_replica, mut rt, lanes) = writing(true);
    lanes.say(&mut rt, question());
    press(&mut rt, "q-dismiss");
    let writes = lanes.taken();
    assert!(
        matches!(writes.as_slice(), [Write::CancelForm { form, .. }] if form == "frm_1"),
        "{}",
        shapes(&writes)
    );
}

#[test]
fn a_subagents_permission_shows_on_its_parents_pane() {
    let (_replica, mut rt, lanes) = writing(true);
    let info = opencode_kit::model::SessionInfo {
        id: "ses_child".into(),
        parent: NATIVE.into(),
        ..Default::default()
    };
    lanes.say(&mut rt, Incoming::Info(info));
    let mut asked = permission("per_child");
    asked["sessionID"] = json!("ses_child");
    lanes.event(&mut rt, "permission.asked", asked);
    assert!(rt.find("perm-once").is_some());
}

/// phux's ACP host for this agent, mid-turn: its view on the terminal.
fn acp_turn(rt: &mut Runtime<Desk>, terminal: &ResourceId) {
    let view = phux_protocol::native_agent::NativeView {
        activation: "act_1".into(),
        backend: "acp".into(),
        connected: true,
        capabilities: phux_protocol::native_agent::NativeCapabilities::default(),
        turn_id: Some("turn_1".to_owned()),
        provider_session_id: Some(NATIVE.to_owned()),
        questions: Vec::new(),
    };
    rt.state
        .inbox
        .questions
        .views
        .insert(terminal.clone(), (agent(), view));
    rt.state.inbox.questions.reconcile();
    settle(rt);
}

#[test]
fn a_permission_phuxs_acp_host_will_ask_stays_out_of_the_dock() {
    let (replica, mut rt, lanes) = writing(true);
    acp_turn(&mut rt, &replica.terminal);
    lanes.event(&mut rt, "permission.asked", permission("per_acp"));
    assert!(rt.find("perm-once").is_none(), "answered over ACP, once");
    assert!(rt.find("prompt").is_some());
    // A question OpenCode asks still shows: phux's ACP host takes none.
    lanes.say(&mut rt, question());
    assert!(rt.find("q-next").is_some());
}

#[test]
fn phuxs_own_question_takes_the_docks_place_while_its_acp_host_asks() {
    use phux_protocol::native_agent::{NativeOption, NativeQuestion};
    let (replica, mut rt, lanes) = writing(true);
    acp_turn(&mut rt, &replica.terminal);
    let option = |id: &str, label: &str| NativeOption {
        id: id.into(),
        label: label.into(),
        description: None,
    };
    let asked = NativeQuestion {
        id: "q_acp".into(),
        kind: "permission".into(),
        title: "Run rm -rf target".into(),
        message: String::new(),
        options: vec![option("once", "Allow once"), option("reject", "Reject")],
        questions: vec![],
        fields: serde_json::Value::Null,
    };
    let terminal = replica.terminal.clone();
    rt.update(|d, _| {
        let (_, view) = d.inbox.questions.views.get_mut(&terminal).unwrap();
        view.questions.push(asked);
        d.inbox.questions.reconcile();
    });
    lanes.event(&mut rt, "permission.asked", permission("per_acp"));
    assert!(
        rt.find("opencode-acp-question").is_some(),
        "phux's own question"
    );
    assert!(texts(&rt).contains("Allow once"), "{}", texts(&rt));
    assert!(rt.find("perm-once").is_none(), "never twice");
    assert!(rt.find("prompt").is_none());
    assert!(lanes.taken().is_empty());
}

/// The composer idle, sending and failed, and each dock, in dark and light.
#[test]
fn opencode_compose_visual_review_frames() {
    type Stage = fn(&mut Runtime<Desk>, &Lanes);
    let scenes: [(&str, &str, Stage); 5] = [
        (
            "idle",
            "the composer under the timeline, focused",
            |rt, _| {
                press(rt, "prompt");
            },
        ),
        ("sending", "a prompt on its way to OpenCode", |rt, lanes| {
            *rt.state.composer_edit_mut() = rune::TextEdit::new("Now add the docks");
            rt.update(Desk::composer_send);
            let _ = lanes.taken();
            settle(rt);
        }),
        (
            "failed",
            "a prompt OpenCode turned away, its words back",
            |rt, lanes| {
                *rt.state.composer_edit_mut() = rune::TextEdit::new("Now add the docks");
                rt.update(Desk::composer_send);
                let id = prompt_id(&lanes.taken()[0]);
                let mut error = refused(400, &format!("/api/session/{NATIVE}/prompt"));
                error.kind = WireKind::Status {
                    status: 400,
                    tag: None,
                    message: Some("The model is not available".to_owned()),
                };
                let session = NATIVE.to_owned();
                lanes.say(rt, Incoming::SendFailed { session, id, error });
            },
        ),
        (
            "permission",
            "OpenCode asking to run a command",
            |rt, lanes| {
                lanes.event(rt, "permission.asked", permission("per_1"));
            },
        ),
        (
            "question",
            "OpenCode's question tool asking",
            |rt, lanes| {
                lanes.say(rt, question());
            },
        ),
    ];
    for (tag, dark) in [("dark", true), ("light", false)] {
        for (scene, what, stage) in scenes {
            let (_replica, mut rt, lanes) = writing(dark);
            stage(&mut rt, &lanes);
            // Past every entrance's motion.
            for _ in 0..4 {
                settle(&mut rt);
            }
            snap(
                &mut rt,
                &format!("opencode-compose-{scene}-{tag}"),
                &format!("an OpenCode pane that holds its endpoint: {what}"),
            );
        }
    }
}
