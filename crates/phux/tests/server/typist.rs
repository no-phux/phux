//! Which client typed last into a pane: in `phux resource show`, and in `phux watch` when it is
//! another one.

use std::error::Error;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::Child;

use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::v2::Change;
use phux_protocol::v2::client::Hello;
use phux_protocol::v2::server::ToClient;
use serde_json::{Value, json};

use crate::cli::{phux, phux_command, with};
use crate::cli_watch::Watch;
use crate::client::{Client, same};
use crate::server::Server;

type Tested = Result<(), Box<dyn Error>>;

const CHANGED: &str = "typist_changed";

fn hello(name: &str, platform: &str) -> Hello {
    Hello {
        platform: Some(platform.to_owned()),
        ..Hello::new(name)
    }
}

/// A client that came over ssh, as `phux stdio-bridge` passes it on there.
struct OverSsh {
    client: Client,
    bridge: Child,
}

impl OverSsh {
    fn new(server: &Server, hello: Hello) -> std::io::Result<Self> {
        let (ours, theirs) = UnixStream::pair()?;
        let bridge = phux_command(server.home.path(), &server.socket())
            .arg("stdio-bridge")
            .env("SSH_CONNECTION", "203.0.113.5 52144 198.51.100.7 22")
            .stdin(OwnedFd::from(theirs.try_clone()?))
            .stdout(OwnedFd::from(theirs))
            .spawn()?;
        let mut client = Client::over(ours);
        client.greet(hello);
        Ok(Self { client, bridge })
    }
}

impl Drop for OverSsh {
    fn drop(&mut self) {
        drop(self.bridge.kill());
        drop(self.bridge.wait());
    }
}

/// The block and the session of a pane.
fn keys(server: &Server, pane: &str) -> (BlockKey, SessionKey) {
    let block = phux(server, &["resource", "show", "--json", pane]).json()["block"].take();
    (same(&block["id"]), same(&block["session"]))
}

fn last(server: &Server, pane: &str) -> Value {
    phux(server, &["resource", "show", "--json", pane]).json()["last_typed_by"].take()
}

#[test]
fn a_script_learns_who_typed_last_and_when_that_is_another() -> Tested {
    let server = Server::new();
    let pane = with(&server, "work", &["cat"]);
    let (block, _) = keys(&server, &pane);
    let mut mac = Client::greets(&server.socket(), hello("desk", "macos"));
    let mut phone = OverSsh::new(&server, hello("pocket", "ios"))?;
    let [at_mac, at_phone] =
        [&mut mac, &mut phone.client].map(|one| one.open_view(block, Some((80, 24))));
    assert_eq!(last(&server, &pane), Value::Null, "to look is not to type");

    let watch = Watch::begins(&server, &["watch", "--json", &pane], &pane);
    let who = |client: &Client, name: &str, platform: &str, remote: bool| {
        json!({
            "client": client.id, "client_name": name, "platform": platform, "remote": remote,
        })
    };
    let is_mac = who(&mac, "desk", "macos", false);
    let is_phone = who(&phone.client, "pocket", "ios", true);
    mac.type_in(at_mac, "one");
    mac.shows(at_mac, "one");
    assert_eq!(last(&server, &pane), is_mac);
    mac.type_in(at_mac, "two");
    mac.shows(at_mac, "onetwo");
    phone.client.type_in(at_phone, "three");
    phone.client.shows(at_phone, "onetwothree");
    assert_eq!(last(&server, &pane), is_phone);
    let printed = phux(&server, &["resource", "show", &pane]).out;
    assert!(
        printed.contains("last typed by: pocket (ios, remote)"),
        "{printed}"
    );
    // A program that sends keys sits at no device.
    phux(&server, &["send-keys", &pane, "four"]);
    mac.shows(at_mac, "four");
    assert_eq!(last(&server, &pane), is_phone);

    let told = watch.rest(&server, &pane);
    let told: Vec<_> = told
        .iter()
        .filter(|line| line["event"] == CHANGED)
        .collect();
    let line = |who: &Value| {
        let mut line = who.clone();
        line["event"] = json!(CHANGED);
        line["terminal"] = json!(pane);
        line
    };
    assert_eq!(told, [&line(&is_mac), &line(&is_phone)], "each once");
    // It stays true of one that left.
    drop(phone);
    assert_eq!(last(&server, &pane), is_phone);
    Ok(())
}

/// The next number of the session, with what is told under it.
fn next_live(client: &mut Client) -> (Option<u64>, Option<Change>) {
    loop {
        if let ToClient::EventSent(sent) = client.hear()
            && sent.session.is_some()
        {
            match sent.event.change.known() {
                Some(change @ (Change::Typed { .. } | Change::Other)) => {
                    return (sent.live, Some(change.clone()));
                }
                Some(_) => {}
                None => return (sent.live, None),
            }
        }
    }
}

#[test]
fn a_new_kind_of_change_reaches_only_who_named_it() {
    let server = Server::new();
    let pane = with(&server, "work", &["cat"]);
    let (block, session) = keys(&server, &pane);
    let mut new = Client::new(&server.socket());
    let mut old = Client::greets(&server.socket(), Hello::new("old"));
    new.watch(session);
    old.watch(session);
    let mut types = Client::new(&server.socket());
    let view = types.open_view(block, Some((80, 24)));
    types.type_in(view, "a");
    let (at, told) = next_live(&mut new);
    assert!(matches!(told, Some(Change::Typed { .. })), "{told:?}");
    assert_eq!(next_live(&mut old), (at, Some(Change::Other)));
}
