//! A flavor that another creator makes since: its blocks on record are of that
//! one from the next start on.

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::OperationId;
use phux_core::block::{FlavorRef, Opaque};
use serde_json::json;

use crate::client::{Client, rand_bytes};
use crate::creators::{announce, declaration, list_done, named};
use crate::door::Door;
use crate::life::session;
use crate::server::Server;

/// The program that had documents once, and the one that has them now.
const OLD: &str = "sh.phux.page";
const NEW: &str = "sh.phux.document";

/// Wait until the block of that name is one of this creator.
fn is_of(client: &mut Client, name: &str, creator: &str) {
    client.until(creator, |client| {
        named(client, name).is_some_and(|block| block.made_by.creator.as_str() == creator)
    });
}

#[test]
fn blocks_go_to_who_makes_their_flavor_now() {
    let mut server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let mut before = Door::open(&server.socket());
    let mut declares = declaration(OLD);
    declares["flavors"][0]["name"] = json!("document");
    before.send_line(&json!({"type": "creator_register", "declaration": declares}).to_string());
    let ready = before.until_type("creator_ready");
    let announced = announce(&ready, "d-1", "Plan", "work").replace("\"room\"", "\"document\"");
    before.send_line(&announced);
    before.until_type("block_announced");
    before.send_line(&list_done(&ready));
    is_of(&mut client, "Plan", OLD);
    drop((client, before));

    server.restart();
    let mut client = Client::new(&server.socket());
    client.watch(work);
    is_of(&mut client, "Plan", NEW);
    // It is asked, and not the one that had the name. It can't begin where its
    // folder would be.
    std::fs::write(server.beside("documents"), "").unwrap();
    let flavor = FlavorRef {
        creator: OLD.parse().unwrap(),
        flavor: "document".parse().unwrap(),
        from: None,
        base: None,
    };
    let options = Opaque {
        format: "document.options/1".into(),
        bytes: b"{}".to_vec().into(),
    };
    let open = Request::open_tab(work, None, &OpenTab::of(Opening::new(flavor, options)));
    let no = client.apply(OperationId::from_bytes(rand_bytes()), &open);
    let no = no.unwrap_err().message;
    assert!(no.contains(NEW), "{no}");
}
