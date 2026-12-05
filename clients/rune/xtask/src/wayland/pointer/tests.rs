//! The virtual pointer against an in-process fake compositor.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::thread;

use super::*;

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// One request: object, opcode, payload.
type Request = (u32, u16, Vec<u8>);

fn message(object: u32, opcode: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = object.to_le_bytes().to_vec();
    out.extend(opcode.to_le_bytes());
    out.extend(u16::try_from(8 + payload.len()).unwrap().to_le_bytes());
    out.extend(payload);
    out
}

/// Answer each `wl_display.sync`; the first also lists `globals` (and a
/// `delete_id` after its `done`, which the client drops). Returns every
/// request once the client hangs up.
fn compositor(mut socket: UnixStream, globals: &[(u32, &str)]) -> Vec<Request> {
    let mut requests = Vec::new();
    let mut registry = 0;
    let mut first = true;
    loop {
        let mut header = [0; 8];
        if socket.read_exact(&mut header).is_err() {
            return requests;
        }
        let object = u32_at(&header, 0);
        let opcode = u16::from_le_bytes([header[4], header[5]]);
        let size = usize::from(u16::from_le_bytes([header[6], header[7]]));
        let mut body = vec![0; size - 8];
        socket.read_exact(&mut body).unwrap();
        if (object, opcode) == (1, 1) {
            registry = u32_at(&body, 0);
        }
        if (object, opcode) == (1, 0) {
            let callback = u32_at(&body, 0);
            let mut reply = Vec::new();
            for (name, interface) in globals.iter().filter(|_| first) {
                let global = [words(&[*name]), string(interface), words(&[2])].concat();
                reply.extend(message(registry, 0, &global));
            }
            reply.extend(message(callback, 0, &words(&[7])));
            if first {
                reply.extend(message(1, 1, &words(&[callback])));
            }
            first = false;
            socket.write_all(&reply).unwrap();
        }
        requests.push((object, opcode, body));
    }
}

fn play(globals: Vec<(u32, &'static str)>, args: &[&str]) -> (Result<()>, Vec<Request>) {
    let (client, server) = UnixStream::pair().unwrap();
    let fake = thread::spawn(move || compositor(server, &globals));
    let args: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let outcome = drive(client, args, || 1234);
    (outcome, fake.join().unwrap())
}

fn sync(callback: u32) -> Request {
    (1, 0, words(&[callback]))
}

#[test]
fn binds_the_manager_and_plays_motion_and_a_click() {
    let globals = vec![(5, "wl_seat"), (9, MANAGER)];
    let (outcome, requests) = play(globals, &["1280", "800", "at", "10", "20", "click"]);
    outcome.unwrap();
    let bind = [words(&[9]), string(MANAGER), words(&[1, 4])].concat();
    let expected: Vec<Request> = vec![
        (1, 1, words(&[2])),
        sync(3),
        (2, 0, bind),
        (4, 0, words(&[0, 5])),
        sync(6),
        (5, 1, words(&[1234, 10, 20, 1280, 800])),
        (5, 4, Vec::new()),
        sync(7),
        (5, 2, words(&[1234, LEFT, 1])),
        (5, 4, Vec::new()),
        sync(8),
        (5, 2, words(&[1234, LEFT, 0])),
        (5, 4, Vec::new()),
        sync(9),
    ];
    assert_eq!(requests, expected);
}

#[test]
fn a_compositor_without_the_manager_is_refused() {
    let (outcome, requests) = play(vec![(5, "wl_seat")], &["1", "1", "down"]);
    let error = outcome.unwrap_err().to_string();
    assert_eq!(error, "this compositor has no wlr-virtual-pointer");
    assert_eq!(requests.len(), 2);
}

#[test]
fn a_closed_connection_and_bad_words_fail_by_name() {
    let (client, mut server) = UnixStream::pair().unwrap();
    let hangup = thread::spawn(move || {
        let mut requests = [0; 24];
        server.read_exact(&mut requests).unwrap();
    });
    let error = drive(client, vec!["1".into(), "1".into()], || 0).unwrap_err();
    hangup.join().unwrap();
    assert_eq!(error.to_string(), "the compositor closed the connection");
    for (args, message) in [
        (&["1", "1", "down", "jump"][..], "unknown word jump"),
        (&["1"], "a number is missing"),
        (&["1", "1", "at", "-3", "4"], "\"-3\" is not a pixel count"),
        (&["1", "1", "wait", "-1"], "\"-1\" is not a wait"),
    ] {
        let (outcome, _) = play(vec![(9, MANAGER)], args);
        assert_eq!(outcome.unwrap_err().to_string(), message);
    }
}

#[test]
fn strings_are_nul_terminated_and_padded() {
    assert_eq!(string("abc"), [4, 0, 0, 0, b'a', b'b', b'c', 0]);
    assert_eq!(
        string("abcd"),
        [5, 0, 0, 0, b'a', b'b', b'c', b'd', 0, 0, 0, 0]
    );
}
