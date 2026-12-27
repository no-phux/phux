//! `phux resource` on a 2.0 server, and what `FLAVORS_READ` answers when a
//! creator that is not a terminal is linked in.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

use phux_client_core::blocks::{OpenTab, Request};
use phux_creator_kit::toy::Echo;
use phux_protocol::v2::client::{CreatorsRead, FlavorsRead};
use phux_protocol::v2::server::ToClient;
use phux_server::server2::{JUDGES_WITHIN, SOCKET};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::cli::{phux, with};
use crate::client::Client;
use crate::life::{command, made, session};
use crate::server::{Server, run, until};

/// Whose window sizes it, who types alone, and what a program in it serves.
#[test]
fn a_block_says_who_is_at_it_and_what_listens_in_it() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let serve = "$s = IO::Socket::INET->new(Listen => 1, LocalAddr => '127.0.0.1') or die; \
                 $| = 1; print 'port ' . $s->sockport . '.'; sleep 60";
    // Not the program that phux started, but one that this one starts.
    let script = "perl -MIO::Socket::INET -e \"$1\"; :";
    let program = command(&["/bin/sh", "-c", script, "sh", serve]);
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(program))));
    let shown = || phux(&server, &["resource", "show", "--json", "work"]).json();
    let ports = until("it listens", || {
        let ports = shown()["ports"].as_array().cloned();
        ports.filter(|ports| !ports.is_empty())
    });
    assert_eq!(ports.len(), 1, "{ports:?}");
    assert_eq!(ports[0]["address"], "127.0.0.1");
    let printed = phux(&server, &["resource", "show", "work"]).out;
    assert!(printed.contains("ports: 127.0.0.1:"), "{printed}");
    assert!(shown()["sized_by"].is_null());

    let view = client.open_view(block, Some((70, 20)));
    client.shows(view, &format!("port {}.", ports[0]["port"]));
    let sized = shown();
    assert_eq!(sized["sized_by"]["client"], client.id);
    assert!(sized["controller"].is_null(), "nobody took the keyboard");
}

/// As every client lists them, and not by name.
#[test]
fn sessions_are_listed_in_the_order_they_have() {
    let server = Server::new();
    for name in ["work", "play"] {
        with(&server, name, &["cat"]);
    }
    assert_eq!(phux(&server, &["ls", "--quiet"]).out, "work\nplay\n");
}

#[test]
fn a_block_can_be_listed_and_shown() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let listed = phux(&server, &["ls", "--json"]).json();
    let sessions = listed["sessions"].as_array().unwrap();
    // Its server has the intake too.
    let work = sessions.iter().find(|one| one["name"] == "work");
    let key = work.unwrap()["key"].as_str().unwrap();
    let resources = phux(&server, &["resource", "list", "--session", key]).json();
    let resources = resources.as_array().unwrap();
    assert!(resources.iter().any(|one| one["block"]["at"] == at));
    assert_eq!(resources[0]["kind"], "terminal");

    let shown = phux(&server, &["resource", "show", "--json", &at]).json();
    assert_eq!(shown["resource"], at);
    assert_eq!(shown["block"]["at"], at);
    assert_eq!(shown["lifecycle"], "running");
    assert_eq!(shown["kind"], "terminal");
    assert_eq!(shown["ports"], serde_json::json!([]));
    assert!(shown["controller"].is_null() && shown["sized_by"].is_null());

    let methods = phux(&server, &["resource", "methods", "--json", &at]).json();
    let screen = methods["methods"]
        .as_array()
        .unwrap()
        .iter()
        .find(|method| method["name"] == "GET_SCREEN")
        .expect("the flavor declares GET_SCREEN");
    assert_eq!(screen["effect"], "read");
    assert_eq!(screen["verb"], "OBSERVE");
    assert_eq!(screen["available"], true);
    assert!(screen["reason"].is_null());
    assert!(methods["block"]["id"].is_string());
}

#[test]
fn a_block_can_be_waited_on() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let gone = phux(&server, &["resource", "wait", "--json", "@99"]);
    assert_eq!(gone.code, Some(1), "{gone:?}");
    let gone: Value = serde_json::from_str(&gone.out).unwrap();
    assert_eq!(gone["outcome"], "gone");

    let slow = phux(
        &server,
        &["resource", "wait", "--timeout", "1s", "--json", &at],
    );
    assert_eq!(slow.code, Some(124), "{slow:?}");
    let slow: Value = serde_json::from_str(&slow.out).unwrap();
    assert_eq!(slow["outcome"], "timed_out");

    let script = "until test -e go; do sleep 0.02; done; exit 3";
    let kept = [
        "spawn",
        "--json",
        "--retain",
        "--session",
        "work",
        "--",
        "/bin/sh",
        "-c",
        script,
    ];
    let kept = phux(&server, &kept).json();
    let ended = format!("@{}", kept["terminal_id"]);
    let go = server.home.path().join("go");
    // Its block is kept, so the end is told whichever comes first.
    let waited = std::thread::scope(|scope| {
        let waits = scope.spawn(|| {
            let args = ["resource", "wait", "--timeout", "10s", "--json", &ended];
            phux(&server, &args)
        });
        std::fs::write(go, "").unwrap();
        waits.join().unwrap()
    });
    assert_eq!(waited.code, Some(0), "{waited:?}");
    let waited = waited.json();
    assert_eq!(waited["outcome"], "exited");
    assert_eq!(waited["exit"]["status"], 3, "{waited}");
    // What has no tree did not close.
    let tree = phux(
        &server,
        &["agent", "tree", "follow", &at, "--until", "x", "--json"],
    );
    assert_eq!(tree.code, Some(1), "{tree:?}");
    assert!(!tree.err.contains("closed"), "{tree:?}");
    let execution = phux(&server, &["resource", "execution", "--request-json", "{}"]);
    assert_ne!(execution.code, Some(0), "{execution:?}");
    assert!(
        execution
            .err
            .contains("`phux resource execution` is not in phux 2.0 yet"),
        "execution is refused, not ignored: {execution:?}"
    );
    let after = phux(
        &server,
        &["resource", "wait", "--json", "--after", "nope", &at],
    );
    assert_eq!(after.refusal().0, "unsupported_server");
}

/// A server with the terminal and `toy.echo`, so the answer cannot be a
/// hard-coded terminal.
struct WithEcho {
    home: tempfile::TempDir,
    stop: CancellationToken,
    thread: Option<JoinHandle<()>>,
}

impl WithEcho {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("two");
        let stop = CancellationToken::new();
        let thread = std::thread::spawn({
            let (dir, stop) = (dir.clone(), stop.clone());
            move || run(dir, Arc::new(Echo::default()), stop, JUDGES_WITHIN)
        });
        until("a socket", || {
            std::os::unix::net::UnixStream::connect(dir.join(SOCKET)).ok()
        });
        Self {
            home,
            stop,
            thread: Some(thread),
        }
    }

    fn socket(&self) -> PathBuf {
        self.home.path().join("two").join(SOCKET)
    }
}

impl Drop for WithEcho {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

#[test]
fn flavors_and_creators_come_from_the_registry() {
    let server = WithEcho::new();
    let mut client = Client::new(&server.socket());
    // The linked creator registers a moment after the socket listens.
    until("toy.echo", || {
        let answer = client.ask(|request_id| {
            CreatorsRead {
                request_id,
                caller: None,
                asked_by: None,
            }
            .into()
        });
        let ToClient::Creators(list) = answer.unwrap() else {
            panic!("not creators");
        };
        assert_ne!(list.more, Some(true), "two creators fit in one answer");
        list.list
            .creators
            .iter()
            .any(|one| {
                one.name.as_str() == "toy.echo" && one.down.is_none() && one.declared.is_some()
            })
            .then_some(())
    });

    let flavors = client
        .ask(|request_id| {
            FlavorsRead {
                request_id,
                caller: None,
                name: Some("line".to_owned()),
                creator: Some("toy.echo".parse().unwrap()),
                host: None,
                asked_by: None,
            }
            .into()
        })
        .unwrap();
    let ToClient::Flavors(flavors) = flavors else {
        panic!("not flavors");
    };
    assert_eq!(flavors.matches.flavors.len(), 1);
    assert_eq!(flavors.options.len(), 1, "options stay in the same order");
    assert_eq!(flavors.matches.flavors[0].made_by.flavor.as_str(), "line");
    assert_eq!(
        flavors.matches.flavors[0].made_by.creator.as_str(),
        "toy.echo"
    );
    assert!(flavors.matches.flavors[0].default);
    assert_ne!(flavors.more, Some(true));

    let other = phux_core::block::HostKey::from_bytes([9; 16]);
    let refused = client.ask(|request_id| {
        FlavorsRead {
            request_id,
            caller: None,
            name: None,
            creator: None,
            host: Some(crate::client::same(&other)),
            asked_by: None,
        }
        .into()
    });
    let refused = refused.unwrap_err();
    assert_eq!(refused.refusal.unwrap().reason, "not_yet");
}

#[test]
fn a_bad_flavor_name_is_refused() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let refused = client.ask(|request_id| {
        FlavorsRead {
            request_id,
            caller: None,
            name: Some("Not A Name".to_owned()),
            creator: None,
            host: None,
            asked_by: None,
        }
        .into()
    });
    assert_eq!(refused.unwrap_err().refusal.unwrap().reason, "wrong_name");
}
