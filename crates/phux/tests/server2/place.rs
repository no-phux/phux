//! Where a 2.0 server may be, and with whom it talks.

use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;

use crate::client::Client;
use crate::server::{Server, refused};

#[test]
fn a_second_server_leaves_the_first_alone() {
    let server = Server::new();
    refused(server.home.path());
    Client::new(&server.socket());
}

/// A 1.x client gets a refusal it can read, and nothing else is answered
/// before a greeting.
#[test]
fn it_talks_only_protocol_2() {
    let server = Server::new();
    let ask = |bytes: &[u8]| {
        let mut stream = UnixStream::connect(server.socket()).unwrap();
        stream.set_read_timeout(Some(crate::server::SOON)).unwrap();
        stream.write_all(bytes).unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        answer
    };
    let hello = phux_protocol::v2::client::Hello {
        major: 1,
        ..phux_protocol::v2::client::Hello::new("old")
    };
    let mut bytes = bytes::BytesMut::new();
    hello.encode(&mut bytes).unwrap();
    assert!(!ask(&bytes).is_empty());

    let mut bytes = bytes::BytesMut::new();
    let ping = phux_protocol::v2::client::Ping { nonce: 1 };
    ping.encode(&mut bytes).unwrap();
    assert!(ask(&bytes).is_empty());
    Client::new(&server.socket());
}

/// Nobody is known before the greeting, so nobody gets much room for one.
#[test]
fn a_long_greeting_is_not_read() -> std::io::Result<()> {
    let server = Server::new();
    let mut bytes = bytes::BytesMut::new();
    let hello = phux_protocol::v2::client::Hello::new("a".repeat(17_000));
    hello.encode(&mut bytes).map_err(std::io::Error::other)?;
    let mut stream = UnixStream::connect(server.socket())?;
    stream.set_read_timeout(Some(crate::server::SOON))?;
    // It hangs up in the middle, which is an error here or there.
    let sent = stream.write_all(&bytes);
    let mut answer = Vec::new();
    let read = sent.and_then(|()| stream.read_to_end(&mut answer));
    let gone = |why: &std::io::Error| {
        use std::io::ErrorKind::{BrokenPipe, ConnectionReset};
        matches!(why.kind(), BrokenPipe | ConnectionReset)
    };
    assert!(read.as_ref().map_or_else(gone, |_| true), "{read:?}");
    assert!(answer.is_empty());
    Ok(())
}
