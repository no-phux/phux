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
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: rune::Mods::default(),
    });
    settle(rt);
    let outgoing = |d: &Desk| d.features.opencode.compose.outgoing.get(session).cloned();
    assert!(matches!(
        outgoing(&rt.state),
        Some(Outgoing::Sending { .. })
    ));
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
        input: Vec::new(),
        can_save: false,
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
    let session = opencode.create_session(&dir).expect("a session").id;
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
