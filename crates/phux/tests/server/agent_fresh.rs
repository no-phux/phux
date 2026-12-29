//! `phux agent session open --fresh`: a session before its agent has a
//! conversation.

use std::error::Error;
use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::thread::spawn;

use serde_json::{Value, json};

use crate::cli::{phux, phux_at, with};
use crate::server::{Server, until};

type Tested = Result<(), Box<dyn Error>>;

fn fresh() -> Value {
    json!({ "id": "ses_1", "directory": "/work", "agent": "build",
        "model": { "provider": "here", "id": "m" } })
}

fn opens(at: &str, fresh: &str) -> [String; 9] {
    let args = ["agent", "session", "open", "--json", "--provider"];
    let args = [&args[..], &["opencode", "--fresh", fresh, at]].concat();
    std::array::from_fn(|at| args[at].to_owned())
}

/// What is told of the pane, but for its session, and that.
fn shown(server: &Server, at: &str) -> (Value, Value) {
    let mut shown = phux(server, &["agent", "show", "--json", at]).json();
    let pane = &mut shown["agents"][0];
    let session = pane["agent_session"].take();
    (pane.take(), session)
}

#[test]
fn a_session_has_its_id_from_the_first_record() {
    // What the program says of another conversation counts until there is one
    // in its session.
    const SAYS: &str = r"printf '\033]7501;id=s0:state=done:app=mytool\033\\'; exec cat";
    let server = Server::new();
    let at = with(&server, "work", &["sh", "-c", SAYS]);
    let (before, none) = until("it says so", || {
        let shown = shown(&server, &at);
        (shown.0["state"] == "done").then_some(shown)
    });
    assert_eq!(none, Value::Null);
    let args = opens(&at, &fresh().to_string());
    let opened = phux(&server, &args.each_ref().map(String::as_str)).json();
    let session = opened["resource"].clone();
    assert_eq!(opened["native_id"], Value::Null);
    let its = |id: Value| json!({ "resource": session, "provider": "opencode", "native_id": id });
    // Nobody has said anything, so the pane says what it said before.
    assert_eq!(shown(&server, &at), (before, its(Value::Null)));

    let emitted = phux(&server, &["agent", "emit", &at, "--type", "prompt"]);
    assert_eq!(emitted.code, Some(0), "{emitted:?}");
    until("its id", || {
        let (pane, session) = shown(&server, &at);
        (session == its(json!("ses_1")) && pane["state"] == "working").then_some(())
    });
}

#[test]
fn what_can_not_begin_is_refused() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let mut elsewhere = fresh();
    elsewhere["directory"] = json!("work");
    for wrong in ["{", "{}", &elsewhere.to_string()] {
        let args = opens(&at, wrong);
        let said = phux(&server, &args.each_ref().map(String::as_str));
        assert_eq!(
            (said.refusal().0.as_str(), said.code),
            ("record_invalid", Some(2))
        );
    }
    let args = opens(&at, &fresh().to_string());
    let mut args = args.each_ref().map(String::as_str).to_vec();
    args.extend(["--native-id", "ses_1"]);
    let both = phux(&server, &args);
    assert_eq!(both.code, Some(2), "{both:?}");
    assert_eq!(shown(&server, &at).1, Value::Null);
}

/// A server that is older skips what it does not know, and so says nothing of
/// it.
#[test]
fn a_server_that_is_too_old_keeps_nothing() -> Tested {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let place = tempfile::tempdir()?;
    let socket = place.path().join("phux2.sock");
    relay(&socket, server.socket())?;
    let args = opens(&at, &fresh().to_string());
    let said = phux_at(place.path(), &socket, &args.each_ref().map(String::as_str));
    let refused = (said.refusal().0, said.code);
    assert_eq!(refused, ("unsupported_server".to_owned(), Some(2)));
    assert_eq!(shown(&server, &at).1, Value::Null);
    Ok(())
}

/// The way to a server that never says `fresh`.
fn relay(socket: &Path, server: std::path::PathBuf) -> Tested {
    const KNOWN: &[u8] = b"\"fresh\"";
    let listener = UnixListener::bind(socket)?;
    spawn(move || {
        while let Ok((client, _)) = listener.accept() {
            let from = UnixStream::connect(&server).unwrap();
            let (mut asks, mut to) = (client.try_clone().unwrap(), from.try_clone().unwrap());
            spawn(move || {
                drop(std::io::copy(&mut asks, &mut to));
                drop(to.shutdown(std::net::Shutdown::Write));
            });
            let (mut from, mut to) = (from, client);
            spawn(move || {
                let mut bytes = vec![0; 1 << 20];
                while let Ok(length @ 1..) = from.read(&mut bytes) {
                    let some = &mut bytes[..length];
                    let at = some.windows(KNOWN.len()).position(|word| word == KNOWN);
                    if let Some(at) = at {
                        some[at + 1] = b'F';
                    }
                    if to.write_all(some).is_err() {
                        break;
                    }
                }
            });
        }
    });
    Ok(())
}
