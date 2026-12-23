//! The pane against a real OpenCode server, through opencode-kit's real
//! workers: the endpoint answer, a prompt from the composer, Stop, and an
//! answer to a request OpenCode no longer has. Ignored by default. Run it
//! against an isolated service (its own HOME, its own port):
//!
//! ```sh
//! RUNE_OPENCODE_E2E_URL=http://127.0.0.1:PORT \
//! RUNE_OPENCODE_E2E_PASSWORD_FILE=/path/to/file \
//!   cargo test --all-features --lib opencode_e2e -- --ignored --nocapture
//! ```

#![allow(
    clippy::print_stderr,
    reason = "a manual run reports what the real server did"
)]

use std::time::{Duration, Instant};

use phux_protocol::agent_endpoint::{
    EndpointAnswer, EndpointAuth, EndpointSecret, ProviderEndpoint,
};
use phux_protocol::wire::frame::CommandValue;
use phux_wire_fixtures::command_value;
use session_view::composer::ComposerHost as _;
use session_view::dock::DockHost as _;

use super::super::super::compose::Outgoing;
use super::super::super::live::{Seen, Stream};
use super::*;

/// The prompt the composer sends.
const PROMPT: &str = "Reply with the single word pong.";

/// Settle until `done`, or panic after `secs`.
fn wait(rt: &mut Runtime<Desk>, secs: u64, what: &str, done: impl Fn(&Desk) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while !done(&rt.state) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
        settle(rt);
    }
}

/// The server's URL and password, from the environment.
fn server() -> (String, String) {
    let url = std::env::var("RUNE_OPENCODE_E2E_URL").expect("RUNE_OPENCODE_E2E_URL");
    let file = std::env::var_os("RUNE_OPENCODE_E2E_PASSWORD_FILE").expect("a password file");
    let password = std::fs::read_to_string(file).expect("the password file");
    (url, password.trim().to_owned())
}

/// A window whose agent pane names `session` and was handed the endpoint,
/// its event stream up.
fn connected(url: String, password: &str, session: &str) -> (Replica, Runtime<Desk>) {
    let port: u16 = url
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .expect("a port");
    let (replica, mut rt) = window_on(endpoint_server(), "opencode", true, true);
    list_agent_on(&replica.client, &replica.terminal, "opencode", session);
    settle(&mut rt);
    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    let request = asked(&replica)[0];
    let endpoint = EndpointAnswer::Endpoint(ProviderEndpoint {
        provider: "opencode".to_owned(),
        url,
        port,
        auth: EndpointAuth::Basic {
            username: "opencode".to_owned(),
            password: EndpointSecret::new(password.to_owned()),
        },
    });
    let value = CommandValue::AgentEndpoint(Box::new(endpoint));
    replica.client.feed(command_value(request, value)).unwrap();
    wait(&mut rt, 15, "the event stream", |d| {
        matches!(
            d.features.opencode.live.seen(&agent()),
            Some(Seen::Open(Stream::Live))
        )
    });
    assert!(rt.find("prompt").is_some(), "the composer is drawn");
    let _ = replica.client.take_outbound();
    (replica, rt)
}

/// Type [`PROMPT`] into the composer and press Return; wait for OpenCode's
/// answer, and when it took the prompt, for the prompt in the timeline.
fn send(rt: &mut Runtime<Desk>, session: &str) {
    let (x, y) = rt.find("prompt").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
    for c in PROMPT.chars() {
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(c.to_string()),
            mods: rune::Mods::default(),
        });
    }
    settle(rt);
    assert_eq!(rt.state.composer_edit().text, PROMPT);
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: rune::Mods::default(),
    });
    // Dispatch Return before polling: a local server can deliver the receipt
    // during the very first poll of settle().
    rt.frame(0.0);
    let outgoing = |d: &Desk| d.features.opencode.compose.outgoing.get(session).cloned();
    assert!(matches!(
        outgoing(&rt.state),
        Some(Outgoing::Sending { .. })
    ));
    settle(rt);
    wait(rt, 20, "OpenCode's answer to the prompt", |d| {
        !matches!(outgoing(d), Some(Outgoing::Sending { .. }))
    });
    match outgoing(&rt.state) {
        None => eprintln!("e2e: prompt accepted and delivered"),
        Some(Outgoing::Queued { .. }) => eprintln!("e2e: prompt accepted, queued"),
        Some(Outgoing::Failed { why }) => {
            eprintln!("e2e: prompt refused: {why}");
            return;
        }
        Some(Outgoing::Sending { .. }) => unreachable!(),
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while !texts(rt).contains(PROMPT) {
        assert!(
            Instant::now() < deadline,
            "the prompt never reached the timeline"
        );
        std::thread::sleep(Duration::from_millis(50));
        settle(rt);
    }
    eprintln!("e2e: the prompt is in the timeline");
}

/// Stop, answered without a complaint.
fn stop(rt: &mut Runtime<Desk>, session: &str) {
    rt.update(Desk::composer_stop);
    assert!(rt.state.features.opencode.compose.stopping(session));
    wait(rt, 20, "Stop's answer", |d| {
        !d.features.opencode.compose.stopping(session)
    });
    let note = rt
        .state
        .features
        .opencode
        .compose
        .note
        .get(session)
        .cloned();
    eprintln!("e2e: Stop answered; note: {note:?}");
    assert!(note.is_none(), "Stop was refused: {note:?}");
}

/// An answer to a permission OpenCode no longer has: refused, said, and
/// the pane stays open.
fn answer_a_settled_request(rt: &mut Runtime<Desk>, session: &str) {
    let gone = opencode_kit::model::Pending::Permission {
        id: "per_e2e_gone".to_owned(),
        session: session.to_owned(),
        action: "bash".to_owned(),
        resources: vec!["true".to_owned()],
        message: String::new(),
        input: None,
        can_save: false,
        automation: None,
        required: false,
    };
    rt.state.features.opencode.compose.pending.push(gone);
    rt.update(|d, _| d.dock_reply_permission("per_e2e_gone", "reject"));
    wait(rt, 20, "the refused answer", |d| {
        d.features.opencode.compose.note.contains_key(session)
    });
    let note = rt
        .state
        .features
        .opencode
        .compose
        .note
        .get(session)
        .cloned();
    eprintln!("e2e: answer to a settled request: {note:?}");
    assert!(
        matches!(
            rt.state.features.opencode.live.seen(&agent()),
            Some(Seen::Open(_))
        ),
        "a refused write never stops the pane"
    );
}

#[test]
#[ignore = "needs an isolated OpenCode server: see the module doc"]
fn opencode_e2e_the_composer_writes_to_a_real_server() {
    let (url, password) = server();
    let opencode = opencode_kit::client::Server::anonymous(&url).with_password(&password);
    let dir = std::env::temp_dir().to_string_lossy().into_owned();
    let session = pollster::block_on(opencode.create_session(&dir))
        .expect("a session")
        .id;
    eprintln!("e2e: session {session}");

    let (replica, mut rt) = connected(url, &password, &session);
    send(&mut rt, &session);
    stop(&mut rt, &session);
    answer_a_settled_request(&mut rt, &session);

    crate::test_support::no_terminal_input(&rt.state);
    assert!(
        replica.client.take_outbound().is_empty(),
        "nothing went to the phux server's terminals"
    );
    let printed = format!("{:?}", rt.state.features);
    assert!(!printed.contains(&password), "the password stays unprinted");
}

/// The pickers list the real server's catalog; a prompt goes with the
/// `plan` agent and a text file, and the server keeps both. With
/// `RUNE_OPENCODE_E2E_MODEL=provider/model` the prompt also picks that
/// model; otherwise it runs on the server's own default.
#[test]
#[ignore = "needs an isolated OpenCode server: see the module doc"]
fn opencode_e2e_pickers_and_files_reach_a_real_server() {
    use opencode_pickers::PickerHost as _;

    let (url, password) = server();
    let opencode = opencode_kit::client::Server::anonymous(&url).with_password(&password);
    let dir = std::env::temp_dir().to_string_lossy().into_owned();
    let session = pollster::block_on(opencode.create_session(&dir))
        .expect("a session")
        .id;
    eprintln!("e2e: session {session}");

    let (_replica, mut rt) = connected(url, &password, &session);
    let listed =
        |d: &Desk| !d.pickers().catalog.agents.is_empty() && !d.pickers().catalog.models.is_empty();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !listed(&rt.state) {
        let oc = &rt.state.features.opencode;
        assert!(
            Instant::now() < deadline,
            "the catalog never listed: front {:?}, active {:?}, {:?}, {:?}",
            oc.front,
            oc.active,
            oc.compose.picks,
            oc.live
        );
        std::thread::sleep(Duration::from_millis(20));
        settle(&mut rt);
    }
    let pk = rt.state.pickers();
    eprintln!(
        "e2e: catalog: agents {:?}, {} models",
        &pk.catalog.agents[..],
        pk.catalog.models.len()
    );
    assert!(
        pk.catalog.agents.iter().any(|a| a == "plan"),
        "OpenCode's plan agent"
    );
    rt.update(|d, tx| {
        d.open_picker(opencode_pickers::Kind::Agent);
        d.choose_picker_tx("plan", tx);
    });
    if let Ok(model) = std::env::var("RUNE_OPENCODE_E2E_MODEL") {
        let key = model.replacen('/', ":", 1);
        rt.update(|d, tx| {
            d.open_picker(opencode_pickers::Kind::Model);
            d.choose_picker_tx(&key, tx);
        });
        eprintln!("e2e: picked model {model}");
    }
    let notes = opencode_kit::model::Attachment {
        mime: "text/plain".to_owned(),
        name: "e2e-notes.txt".to_owned(),
        bytes: b"phux e2e attachment\n".to_vec().into(),
        media: None,
    };
    rt.update(|d, _| {
        d.composer_paste_attachment(notes);
    });
    assert_eq!(rt.state.composer_attachments().len(), 1);
    send(&mut rt, &session);
    wait(&mut rt, 20, "the session to run with plan", |d| {
        d.picker_running().is_some_and(|r| r.agent == "plan")
    });
    eprintln!("e2e: the server runs the session with plan");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !texts(&rt).contains("e2e-notes.txt") {
        assert!(
            Instant::now() < deadline,
            "the file never reached the timeline"
        );
        std::thread::sleep(Duration::from_millis(50));
        settle(&mut rt);
    }
    eprintln!("e2e: the file is in the timeline");
    stop(&mut rt, &session);
}
