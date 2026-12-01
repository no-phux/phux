use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixListener;
use std::time::Duration;

use phux_client_runtime::Runtime as ClientRuntime;
use phux_client_runtime::control::ControlOptions;
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::forward::ForwardOp;
use phux_protocol::wire::frame::{AgentEvent, Command, FrameKind};
use rune::{Key, Tx};

use super::*;
use crate::launch::Resolved;
use crate::wire_fixture::{hello_with, outbound};

fn string(value: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(value.len()).unwrap().to_be_bytes().to_vec();
    out.extend(value);
    out
}

/// A local agent holding one key, `k`, under `me@here`.
fn agent(dir: &tempfile::TempDir) -> PathBuf {
    let path = dir.path().join("agent.sock");
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut len = [0; 4];
            if stream.read_exact(&mut len).is_err() {
                continue;
            }
            let mut message = vec![0; u32::from_be_bytes(len) as usize];
            stream.read_exact(&mut message).unwrap();
            let answer = if message[0] == 11 {
                let mut list = vec![12, 0, 0, 0, 1];
                list.extend(string(b"k"));
                list.extend(string(b"me@here"));
                list
            } else {
                vec![14]
            };
            stream.write_all(&string(&answer)).unwrap();
        }
    });
    path
}

fn connected() -> (Arc<Client>, Desk) {
    let client = Arc::new(ClientRuntime::embedded(ControlOptions::default()));
    let mut desk = Desk::with_preferences(
        &Resolved::offline("agent"),
        None,
        rune::prefs::Prefs::memory(),
    );
    desk.connection.client = Some(client.clone());
    desk.connection.status = Status::Attached;
    connect(&client);
    desk.connection.epoch = client.connection_epoch();
    (client, desk)
}

fn connect(client: &Client) {
    client.with_control(ControlPlane::connection_opened);
    client
        .feed(hello_with(1, &[ServerFeatureExt::ForwardAgent]))
        .unwrap();
    outbound(client);
}

fn ops(client: &Client) -> Vec<ForwardOp> {
    let sent = outbound(client).into_iter();
    sent.filter_map(|frame| match frame {
        FrameKind::Command {
            command: Command::Forward { op },
            ..
        } => Some(op),
        _ => None,
    })
    .collect()
}

fn offer(dir: &tempfile::TempDir) -> Offer {
    Offer {
        host: "mini".to_owned(),
        agent: Ok(agent(dir)),
        keys: None,
    }
}

fn sign(desk: &mut Desk, client: &Arc<Client>, id: u64) {
    let mut message = vec![13];
    message.extend(string(b"k"));
    message.extend(string(b"data"));
    message.extend([0; 4]);
    client
        .feed(FrameKind::Event {
            terminal: Some(ResourceId::local(4)),
            event: AgentEvent::SshAgentRequest { id, message },
            stamp: None,
        })
        .unwrap();
    for event in client.take_events() {
        desk.apply(client, event, &mut Tx::default());
    }
}

/// Pump until `done`.
fn until(desk: &mut Desk, client: &Arc<Client>, done: impl Fn(&Desk) -> bool) {
    for _ in 0..500 {
        desk.pump_agent(client);
        if done(desk) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the agent never got there: {:?}", desk.pending);
}

/// The replies sent back, once there is one.
fn replied(desk: &mut Desk, client: &Arc<Client>) -> Vec<ForwardOp> {
    for _ in 0..500 {
        desk.pump_agent(client);
        let ops = ops(client);
        if !ops.is_empty() {
            return ops;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no reply");
}

fn reply(id: u64, message: u8) -> [ForwardOp; 1] {
    let message = vec![message];
    [ForwardOp::AgentReply { id, message }]
}

const fn asked(desk: &Desk) -> bool {
    matches!(desk.pending, Some(Pending::SshSign(_)))
}

#[test]
fn a_signature_waits_in_the_confirm_bar_and_only_the_chord_signs() {
    let dir = tempfile::tempdir().unwrap();
    let (client, mut desk) = connected();
    desk.connection.agent.offered = Some(desk.connection.epoch);
    desk.offer_agent(&client, offer(&dir));
    assert_eq!(ops(&client), [ForwardOp::AgentOffer]);

    sign(&mut desk, &client, 7);
    until(&mut desk, &client, asked);
    let Some(Pending::SshSign(text)) = &desk.pending else {
        unreachable!()
    };
    for needle in ["pane @4 on mini", "SHA256:", "(me@here)"] {
        assert!(text.contains(needle), "{needle}: {text}");
    }
    let mut tx = Tx::default();
    let mut key = |desk: &mut Desk, key: Key, chord: bool| {
        let mut event = crate::keys::plain(key);
        if chord {
            event.mods.cmd = true;
            event.mods.shift = !cfg!(target_os = "macos");
        }
        desk.agent_sign_key(&event, &mut tx)
    };
    // Too soon for the chord, and typing never answers.
    assert_eq!(key(&mut desk, Key::Enter, true), Some(false));
    let shown = &mut desk.connection.agent.asking.as_mut().unwrap().1;
    *shown = shown.map(|at| at - QUESTION_ARMING);
    for typed in [Key::Enter, Key::Text("y".into()), Key::Text("a".into())] {
        assert_eq!(key(&mut desk, typed, false), Some(false));
    }
    assert!(asked(&desk));
    assert_eq!(key(&mut desk, Key::Enter, true), Some(true));
    assert_eq!(replied(&mut desk, &client), reply(7, 14));

    // Escape refuses; so does anything else that takes the bar down.
    sign(&mut desk, &client, 8);
    until(&mut desk, &client, asked);
    assert_eq!(key(&mut desk, Key::Escape, false), Some(true));
    assert_eq!(replied(&mut desk, &client), reply(8, 5));
    sign(&mut desk, &client, 9);
    until(&mut desk, &client, asked);
    desk.cancel_pending();
    assert_eq!(replied(&mut desk, &client), reply(9, 5));
}

/// A question waits for one already up, and is gone with its connection.
#[test]
fn a_question_waits_its_turn_and_ends_with_its_connection() {
    let dir = tempfile::tempdir().unwrap();
    let (client, mut desk) = connected();
    desk.connection.agent.offered = Some(desk.connection.epoch);
    desk.offer_agent(&client, offer(&dir));
    ops(&client);
    desk.pending = Some(Pending::Close(ResourceId::local(1)));
    sign(&mut desk, &client, 7);
    until(&mut desk, &client, |d| d.connection.agent.asking.is_some());
    assert_eq!(desk.pending, Some(Pending::Close(ResourceId::local(1))));
    desk.pending = None;
    until(&mut desk, &client, asked);

    desk.connection.epoch += 1;
    desk.pump_agent(&client);
    assert!(!asked(&desk) && desk.connection.agent.asking.is_none());
    // The answer to the old connection's request is not sent on this one.
    std::thread::sleep(Duration::from_millis(50));
    desk.pump_agent(&client);
    assert!(ops(&client).is_empty());
}

/// A link prompt and a signature take turns: the signature waits for the
/// link's answer, and a link asked for meanwhile is declined unasked.
#[test]
fn a_link_prompt_and_a_signature_take_turns() {
    let dir = tempfile::tempdir().unwrap();
    let (client, mut desk) = connected();
    desk.connection.agent.offered = Some(desk.connection.epoch);
    desk.offer_agent(&client, offer(&dir));
    let pane = ResourceId::local(1);
    let link = "https://id.example/";
    assert!(desk.open_url_asked(pane.clone(), 3, link));
    sign(&mut desk, &client, 7);
    until(&mut desk, &client, |d| d.connection.agent.asking.is_some());
    assert!(matches!(desk.pending, Some(Pending::OpenUrl(_))));
    desk.cancel_pending();
    until(&mut desk, &client, asked);
    desk.connection.resources.link_declined = None;
    assert!(!desk.open_url_asked(pane, 4, link));
    assert!(asked(&desk), "still the signature");
}

/// Each connection offers once: the first, and the one after a reconnect.
#[test]
fn a_reconnect_offers_again() {
    let dir = tempfile::tempdir().unwrap();
    let (client, mut desk) = connected();
    desk.connection.agent.test_offer = Some(offer(&dir));
    for _ in 0..2 {
        desk.connection.epoch = client.connection_epoch();
        desk.pump_agent(&client);
        assert_eq!(ops(&client), [ForwardOp::AgentOffer]);
        desk.pump_agent(&client);
        assert!(ops(&client).is_empty());
        client.with_control(|control| control.connection_lost(None));
        connect(&client);
    }
}

/// Nothing to serve is said once and sends nothing.
#[test]
fn a_missing_agent_is_said_once() {
    let (client, mut desk) = connected();
    for first in [true, false] {
        let offer = Offer {
            host: "mini".to_owned(),
            agent: Err("no agent".to_owned()),
            keys: None,
        };
        assert_eq!(desk.offer_agent(&client, offer), first);
    }
    assert!(ops(&client).is_empty());
}
