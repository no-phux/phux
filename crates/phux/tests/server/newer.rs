//! What a server hears from clients of a later version, and from none at all.
//! How each message is read is tested in `phux-wire-fixtures`.

use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};

use bytes::BytesMut;
use phux_client_core::blocks::Request;
use phux_protocol::v2::client::{Apply, FromClient, Hello, HostRead};
use phux_protocol::v2::server::{Failed, Failure, ToClient};
use phux_protocol::wire::frame::{ErrorCode, MAX_FRAME_LEN, MAX_PRE_HELLO_FRAME_LEN};

use crate::client::{Client, rand_bytes, same};
use crate::life::session;
use crate::line::Computer;
use crate::server::Server;

/// A type and a field that no message has.
const UNKNOWN: u8 = 0x7C;
const LATER: [u8; 4] = [99, 0, 1, 7];

fn framed(byte: u8, fields: &[u8]) -> Vec<u8> {
    let length = u32::try_from(fields.len() + 1).unwrap();
    [&length.to_be_bytes()[..], &[byte], fields].concat()
}

/// The message with one more field.
fn with_more(message: impl Into<FromClient>) -> Vec<u8> {
    let bytes = encoded(message);
    framed(bytes[4], &[&bytes[5..], &LATER].concat())
}

fn encoded(message: impl Into<FromClient>) -> Vec<u8> {
    let mut bytes = BytesMut::new();
    message.into().encode(&mut bytes).unwrap();
    bytes.to_vec()
}

fn refusal(client: &mut Client, of: u32) -> Failed {
    loop {
        if let ToClient::Failed(failed) = client.hear()
            && failed.request_id == Some(of)
        {
            return failed;
        }
    }
}

#[test]
fn what_it_does_not_know_is_answered_and_the_rest_goes_on() {
    let server = Server::new();
    let mut client = Client::silent(&server.socket());
    let mut hello = Hello::new("a later one");
    hello.minor += 1;
    hello.features = Some(vec!["later.thing".to_owned()]);
    hello.max_chunk_bytes = Some(u32::MAX);
    client.raw(&with_more(hello));
    assert!(matches!(client.hear(), ToClient::HelloOk(_)));

    client.raw(&framed(UNKNOWN, &LATER));
    let ToClient::NotKnown(not_known) = client.hear() else {
        panic!("it was not told");
    };
    assert_eq!(not_known.byte, UNKNOWN);
    client.raw(&framed(UNKNOWN, &[1, 0, 4, 0, 0, 3, 232]));
    let failed = refusal(&mut client, 1000);
    assert_eq!(failed.code, ErrorCode::Unsupported);
    assert_eq!(failed.outcome, Some(Failure::Refused));

    let read = HostRead {
        request_id: 1001,
        caller: None,
        asked_by: None,
    };
    client.raw(&with_more(read));
    let ToClient::HostViewed(viewed) = client.hear() else {
        panic!("it was not read");
    };
    assert_eq!(viewed.request_id, 1001);
}

/// Not even the part that it knows.
#[test]
fn a_change_it_knows_in_part_is_not_done() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let rename = Request::rename_session(work, "other".to_owned());
    let apply = Apply {
        request_id: 1000,
        caller: None,
        operation: same(&phux_core::OperationId::from_bytes(rand_bytes())),
        op: Box::new(same(rename.op())),
        options: None,
        asked_by: None,
    };
    let known = String::from_utf8_lossy(&encoded(apply.clone())).contains("session_rename");
    assert!(known, "the word is another by now");
    let mut later = encoded(apply);
    let change = b"session_rename";
    let at = later.windows(change.len()).position(|part| part == change);
    later[at.unwrap()] = b'S';
    client.raw(&later);
    let failed = refusal(&mut client, 1000);
    assert_eq!(failed.code, ErrorCode::Unsupported);
    assert!(failed.is_from_older(), "{failed:?}");
    let names = client.host_view().sessions;
    let mut names = names.iter().map(|line| line.session.name.as_str());
    assert!(names.any(|name| name == "work"));
}

/// Whoever sends such bytes hears why, if it said hello before, and nobody
/// else is worse off for it.
#[test]
fn bytes_that_are_no_message_end_their_connection_alone() {
    let server = Server::new();
    let socket = server.socket();
    let mut other = Client::new(&socket);
    let half = framed(0x61, &[2, 4, 8]);
    let too_long = (MAX_FRAME_LEN + 1).to_be_bytes().to_vec();
    let again = encoded(Hello::new("the same"));
    for bytes in [half, too_long, vec![0; 4], again] {
        let mut client = Client::new(&socket);
        client.raw(&bytes);
        assert_ne!(client.last_words(), "", "{bytes:?}");
        assert!(client.is_over());
    }
    let early = (MAX_PRE_HELLO_FRAME_LEN + 1).to_be_bytes();
    for bytes in [&early[..], &[0; 4], &framed(UNKNOWN, &LATER)] {
        let mut client = Client::silent(&socket);
        client.raw(bytes);
        assert!(client.is_over(), "{bytes:?}");
    }
    other.host_view();
}

/// The test says so to its server.
const OVER: &[u8] = b"over";

/// It runs, but no command of this phux can use it, so no script goes on.
#[test]
fn a_server_of_another_version_is_not_taken_for_one() -> Result<(), Box<dyn std::error::Error>> {
    let here = Computer::new()?;
    std::fs::create_dir_all(here.socket().parent().ok_or("no folder")?)?;
    let listener = UnixListener::bind(here.socket())?;
    let refuses = std::thread::spawn(move || {
        let refusal = Failed {
            request_id: None,
            code: ErrorCode::VersionIncompatible,
            message: "incompatible protocol: client offered 2.0.0, server requires 3.x; \
                      update phux there"
                .to_owned(),
            refusal: None,
            outcome: None,
            operation: None,
        };
        let mut words = BytesMut::new();
        refusal.encode(&mut words).unwrap();
        // Whoever only looks whether somebody is there says nothing.
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut said = [0; 1024];
            match stream.read(&mut said).unwrap() {
                0 => {}
                n if said[..n] == *OVER => break,
                _ => drop(stream.write_all(&words)),
            }
        }
    });
    for args in [
        &["server", "--ensure"][..],
        &["server", "--ensure", "--json"],
        &["ls"],
        &["kill", "--server"],
    ] {
        let said = here.phux(args)?;
        let all = said.out + &said.err;
        assert_eq!(said.code, Some(1), "{args:?}: {all}");
        assert!(all.contains("older than the server"), "{all}");
        assert!(all.contains("phux update"), "{all}");
        assert!(!all.contains("kill") && !all.contains("\"running\":true"));
    }
    UnixStream::connect(here.socket())?.write_all(OVER)?;
    refuses.join().expect("it refused all");
    Ok(std::fs::remove_file(here.socket())?)
}
