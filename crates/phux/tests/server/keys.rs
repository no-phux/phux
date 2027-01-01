//! The ssh keys of a client, for what runs on the server.

use bytes::Bytes;
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::OperationId;
use phux_core::block::BlockKey;
use phux_protocol::v2::client::BlockRead;
use phux_protocol::v2::host::{
    JSON, SSH_AGENT, SSH_NEXT, SSH_REPLY, SshAsked, read_ssh_asked, ssh_replied_bytes,
};
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::v2::terminal::{NOTIFY, Notify};
use phux_protocol::v2::{self as wire};
use phux_protocol::wire::frame::ErrorCode;
use serde_json::json;

use crate::cli::phux;
use crate::client::{Client, rand_bytes};
use crate::life::{command, made, session};
use crate::person::configure;
use crate::read::read;
use crate::server::Server;

/// The number of the read that waits for a request, which no other has.
const WAITS: u32 = 900;

/// Asks `SSH_AUTH_SOCK` for its keys for each line that is typed, as ssh does,
/// and to sign for one that is not empty.
const LISTS: &str = "import os,socket,sys
s=socket.socket(socket.AF_UNIX)
s.connect(os.environ['SSH_AUTH_SOCK'])
print('ready',flush=True)
for l in sys.stdin:
  m=bytes([13,0,0,0,3])+b'key'+bytes([0,0,0,1])+b'd'+bytes(4) if l.strip() else bytes([11])
  s.sendall(len(m).to_bytes(4,'big')+m)
  n=int.from_bytes(s.recv(4),'big')
  print('got',s.recv(n).hex()+'.',flush=True)";

fn offer(client: &mut Client) {
    client.send(BlockRead {
        request_id: WAITS,
        caller: None,
        to: Box::new(wire::Target::Host),
        method: SSH_NEXT.to_owned(),
        args: wire::Opaque::new(JSON, "{}"),
        asked_by: None,
    });
}

fn asked(client: &mut Client) -> SshAsked {
    loop {
        if let ToClient::BlockResult(answer) = client.hear()
            && answer.request_id == WAITS
        {
            assert_eq!(answer.result.format.as_str(), SSH_AGENT);
            return read_ssh_asked(&answer.result.bytes).unwrap();
        }
    }
}

fn answer(client: &mut Client, id: u64, message: &[u8]) -> Result<ToClient, Failed> {
    let args = wire::Opaque::new(SSH_AGENT, ssh_replied_bytes(id, message));
    let operation = OperationId::from_bytes(rand_bytes());
    client.call(wire::Target::Host, SSH_REPLY, args, operation, false)
}

fn noted(client: &Client, block: BlockKey) -> Vec<String> {
    let said = client.said.iter();
    let said = said.filter(|(of, name, _)| *of == block && name == NOTIFY);
    said.map(|(_, _, body)| {
        let note: Notify = serde_json::from_slice(&body.bytes).unwrap();
        note.body.unwrap()
    })
    .collect()
}

/// It is asked with the block it is for, and nobody else can answer. With no
/// client to ask, or once that has left, a program gets a no at once, and the
/// block says so.
#[test]
fn a_program_uses_the_keys_of_the_client_that_offers_them() {
    let home = tempfile::tempdir().unwrap();
    configure(home.path(), "[forward]\nagent = true\n").unwrap();
    let server = Server::at(home);
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let program = command(&["python3", "-c", LISTS]);
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(program))));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    client.type_in(view, "\r");
    client.shows(view, "got 05.");
    client.until("it is said", |client| !noted(client, block).is_empty());
    assert!(noted(&client, block)[0].contains("no client offers an agent"));

    let mut other = Client::new(&server.socket());
    let mut lender = Client::new(&server.socket());
    offer(&mut lender);
    // Its offer is read before this.
    lender.host_view();
    client.type_in(view, "\r");
    let one = asked(&mut lender);
    assert_eq!(one.block, Some(*block.as_bytes()));
    assert_eq!(one.message, Bytes::from_static(&[11]));
    let no = answer(&mut other, one.id, &[12, 1]).unwrap_err();
    assert_eq!(no.code, ErrorCode::InvalidCommand);
    answer(&mut lender, one.id, &[12, 0, 0, 0, 0]).unwrap();
    client.shows(view, "got 0c00000000.");

    // What comes while it does not wait is there when it asks again.
    client.type_in(view, "\r");
    offer(&mut lender);
    let two = asked(&mut lender);
    assert_ne!(two.id, one.id);
    drop(lender);
    let refused = |times| {
        move |client: &Client| client.views[&view].text().matches("got 05.").count() == times
    };
    client.until("it is refused", refused(2));

    // Nor is one asked that left before its offer was read.
    let mut brief = Client::new(&server.socket());
    offer(&mut brief);
    drop(brief);
    client.type_in(view, "\r");
    client.until("it is refused again", refused(3));
}

/// Who lends and each signature are in the server's own audit log, as on 1.x,
/// and never what was signed.
#[test]
fn signatures_are_in_the_audit_log() {
    let home = tempfile::tempdir().unwrap();
    configure(home.path(), "[forward]\nagent = true\n").unwrap();
    let server = Server::at(home);
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let program = command(&["python3", "-c", LISTS]);
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(program))));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    client.type_in(view, "sign\r");
    client.shows(view, "got 05.");
    let mut lender = Client::new(&server.socket());
    offer(&mut lender);
    lender.host_view();
    client.type_in(view, "sign\r");
    let one = asked(&mut lender);
    answer(&mut lender, one.id, &[14, 0, 0, 0, 0]).unwrap();
    client.shows(view, "got 0e00000000.");

    let said = phux(&server, &["audit", "tail", "--json"]);
    assert_eq!(said.code, Some(0), "{said:?}");
    let records = said.out.lines().map(serde_json::from_str);
    // The answer to a request is a call too, and in there as such. When a minute
    // ends meanwhile, what was only read in it is summed up.
    let others = ["command", "command.summary"];
    let is_of_keys = |it: &serde_json::Value| !others.iter().any(|other| it["kind"] == *other);
    let records = records.map(Result::unwrap).filter(is_of_keys);
    let records: Vec<serde_json::Value> = records.collect();
    let told: Vec<_> = records
        .iter()
        .map(|it| {
            let what = [&it["kind"], &it["outcome"]].map(|it| it.as_str().unwrap());
            (what, &it["detail"]["request"])
        })
        .collect();
    let id = json!(one.id);
    let all = [
        (["forward.agent.sign", "denied"], &json!(null)),
        (["forward.agent.offer", "allowed"], &json!(null)),
        (["forward.agent.sign", "allowed"], &id),
    ];
    assert_eq!(told, all);
    let key = records[2]["target"].as_str().unwrap();
    assert!(key.starts_with("SHA256:"), "{key}");
    assert_eq!(phux(&server, &["audit", "verify"]).code, Some(0));
}

/// Without it in the config nothing is forwarded. Who only looks never lends.
#[test]
fn keys_are_lent_only_where_the_config_says_so_and_by_who_may_type() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let no = read(&mut client, SSH_NEXT, &json!({})).unwrap_err();
    assert!(no.message.contains("[forward] agent"), "{}", no.message);
    let mut looker = Client::that_looks(&server.socket());
    let no = read(&mut looker, SSH_NEXT, &json!({})).unwrap_err();
    assert_eq!(no.code, ErrorCode::PermissionDenied);
}
