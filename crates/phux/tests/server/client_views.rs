//! `phux clients` and `phux watch --clients`: what each client shows.

use std::io::{BufRead as _, BufReader};
use std::process::Stdio;
use std::sync::mpsc::channel;
use std::time::Duration;

use phux_protocol::v2::client::Showing;
use serde_json::{Value, json};

use crate::cli::{phux, phux_command, with};
use crate::client::{Client, same};
use crate::server::{SOON, Server, until};

/// Long enough for an event that should not come.
const QUIET: Duration = Duration::from_millis(300);

/// What a client says when it shows this pane, as `phux ls` lists it.
fn at(server: &Server, pane: &str) -> (Showing, Value) {
    let listed = phux(server, &["ls", "--json"]).json();
    let find = |rows: &str, key: &str, is: &Value| {
        let mut rows = listed[rows].as_array().unwrap().iter();
        rows.find(|row| row[key] == *is).unwrap().clone()
    };
    let block = find("blocks", "at", &json!(pane));
    let session = find("sessions", "key", &block["session"]);
    let tab = &block["place"]["tab"];
    let showing = Showing {
        session: Some(same(&session["key"])),
        tab: Some(same(tab)),
        block: Some(same(&block["id"])),
        zoomed: None,
        visible: None,
    };
    let viewing = json!({ "session": session["name"], "tab": tab, "pane": pane });
    (showing, viewing)
}

fn row(server: &Server, client: u32) -> Option<Value> {
    let listed = phux(server, &["clients", "--json"]).json();
    let mut rows = listed["clients"].as_array().unwrap().iter();
    rows.find(|row| row["client"] == client).cloned()
}

#[test]
fn what_each_client_shows_is_listed_and_each_switch_told_once() {
    let server = Server::new();
    let first = with(&server, "work", &["cat"]);
    let args = [
        "spawn", "--target", &first, "--split", "vertical", "--", "cat",
    ];
    let beside = phux(&server, &args).out.trim().to_owned();
    let other = with(&server, "other", &["cat"]);
    let mut person = Client::new(&server.socket());
    let silent = Client::new(&server.socket());

    let nothing = json!({
        "client": silent.id, "name": "a test", "platform": null, "viewing": null,
    });
    assert_eq!(row(&server, silent.id), Some(nothing));

    let mut watch = phux_command(server.home.path(), &server.socket())
        .args(["watch", "--clients", "--json"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let out = BufReader::new(watch.stdout.take().unwrap());
    let (told, lines) = channel::<Value>();
    std::thread::spawn(move || {
        for line in out.lines().map_while(Result::ok) {
            drop(told.send(serde_json::from_str(&line).unwrap()));
        }
    });

    // It has begun once it tells of a switch.
    let places = [&first, &other].map(|pane| at(&server, pane));
    let mut n = 0;
    until("it has begun", || {
        n += 1;
        person.send(places[n % 2].0.clone());
        lines.recv_timeout(QUIET).ok()
    });
    while lines.recv_timeout(QUIET).is_ok() {}
    person.send(places[n % 2].0.clone());
    assert!(lines.recv_timeout(QUIET).is_err(), "that is no switch");

    let to = if n % 2 == 0 { &other } else { &first };
    for pane in [&beside, to] {
        let (showing, viewing) = at(&server, pane);
        person.send(showing);
        let mut line = lines.recv_timeout(SOON).unwrap();
        let event = line.as_object_mut().unwrap().remove("event");
        assert_eq!(event, Some(json!("client-view-changed")));
        assert_eq!(line["viewing"], viewing);
        assert_eq!(Some(line), row(&server, person.id));
        assert!(lines.recv_timeout(QUIET).is_err(), "it is told once");
    }

    // One in the background shows nothing, and that is told too.
    person.send(Showing {
        session: None,
        tab: None,
        block: None,
        zoomed: None,
        visible: None,
    });
    let line = lines.recv_timeout(SOON).unwrap();
    assert_eq!(line["client"], person.id);
    assert_eq!(line["viewing"], Value::Null);
    person.send(at(&server, &first).0);
    assert_eq!(lines.recv_timeout(SOON).unwrap()["viewing"]["pane"], *first);
    let id = person.id;
    drop(person);
    let line = lines.recv_timeout(SOON).unwrap();
    assert_eq!(
        (&line["client"], &line["viewing"]),
        (&json!(id), &json!(null))
    );
    drop(silent);
    assert!(
        lines.recv_timeout(QUIET).is_err(),
        "it never showed anything"
    );
    watch.kill().unwrap();
    watch.wait().unwrap();
}

#[test]
fn an_event_of_another_stream_is_refused() {
    let server = Server::new();
    let pane = with(&server, "work", &["cat"]);
    for args in [
        &["watch", "--json", "--clients", "--until", "bell"][..],
        &["watch", "--json", "--all", "--until", "client-view-changed"],
        &["watch", "--json", "--until", "client-view-changed", &pane],
    ] {
        assert_eq!(phux(&server, args).refusal().0, "unknown_event_name");
    }
}
