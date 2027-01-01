//! Every number that a client or a program sends, as large and as small as it
//! can be written. One that does not fit is refused. None ends the server.

use phux_protocol::v2::terminal::{SCREEN, TYPED, VT};
use serde_json::{Value, json};

use crate::client::{Client, rand_bytes};
use crate::creators::{announce, block_id, declaration, list_done};
use crate::door::Door;
use crate::life::{made, session, sh};
use crate::server::{STAYS_ENDED, Server};

use phux_client_core::blocks::{OpenTab, Request};

/// Every message that there is, with the kind of each field.
const SCHEMA: &str = include_str!("../../../../docs/spec/wire-schema-2.json");
/// One of each, with every field.
const FRAMES: &str = include_str!("../../../phux-wire-fixtures/tests/v2/frames.txt");

/// For a number of any width.
const ODD: [&str; 10] = [
    "0",
    "1",
    "-1",
    "65535",
    "2147483648",
    "4294967295",
    "9223372036854775807",
    "9223372036854775808",
    "18446744073709551614",
    "18446744073709551615",
];

/// Stands for the view that there is when it is sent.
const ITS_VIEW: [u8; 8] = [0x5E; 8];

#[derive(Clone)]
struct Field {
    id: u8,
    name: String,
    kind: String,
    value: Vec<u8>,
}

#[derive(Clone)]
struct Message {
    name: String,
    byte: u8,
    fields: Vec<Field>,
}

/// What there is on the server, in place of what is in the frames.
struct Here {
    host: [u8; 16],
    session: [u8; 16],
    block: [u8; 16],
    /// The same as in JSON.
    texts: [String; 4],
    tab: String,
}

fn hex(text: &str) -> Vec<u8> {
    let digits = text.as_bytes().chunks(2);
    digits
        .map(|two| u8::from_str_radix(std::str::from_utf8(two).unwrap(), 16).unwrap())
        .collect()
}

/// The messages of clients, as they were recorded.
fn recorded() -> Vec<Message> {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let rows = schema["messages"].as_array().unwrap();
    let mut all: Vec<Message> = Vec::new();
    let mut row = &Value::Null;
    for line in FRAMES.lines().filter(|line| !line.is_empty()) {
        let Some(field) = line.strip_prefix("  ") else {
            row = rows.iter().find(|row| row["name"] == line).unwrap();
            if row["from"] != "client" {
                break;
            }
            let byte = row["type_byte"].as_str().unwrap();
            all.push(Message {
                name: line.to_owned(),
                byte: u8::from_str_radix(&byte[2..], 16).unwrap(),
                fields: Vec::new(),
            });
            continue;
        };
        let (id, value) = field.split_once(' ').unwrap();
        let id: u8 = id.parse().unwrap();
        let fields = row["fields"].as_array().unwrap();
        let about = fields.iter().find(|field| field["id"] == id).unwrap();
        let is_json = value.starts_with(['{', '"']);
        all.last_mut().unwrap().fields.push(Field {
            id,
            name: about["name"].as_str().unwrap().to_owned(),
            kind: about["type"].as_str().unwrap().to_owned(),
            value: if is_json { value.into() } else { hex(value) },
        });
    }
    all
}

impl Message {
    fn field(&mut self, name: &str) -> &mut Field {
        let found = self.fields.iter_mut().find(|field| field.name == name);
        found.unwrap_or_else(|| panic!("{}.{name}", self.name))
    }

    fn with(&self, name: &str, value: impl Into<Vec<u8>>) -> Self {
        let mut other = self.clone();
        other.field(name).value = value.into();
        other
    }

    fn frame(&self) -> Vec<u8> {
        let mut body = vec![self.byte];
        for field in &self.fields {
            body.extend([field.id, 4]);
            let mut left = field.value.len();
            while left >= 0x80 {
                body.push(u8::try_from(left & 0x7F).unwrap() | 0x80);
                left >>= 7;
            }
            body.push(u8::try_from(left).unwrap());
            body.extend(&field.value);
        }
        let mut frame = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
        frame.extend(body);
        frame
    }

    /// About what is there, and not for somebody else.
    fn here(mut self, here: &Here) -> Self {
        self.fields
            .retain(|field| !["caller", "asked_by"].contains(&field.name.as_str()));
        for field in &mut self.fields {
            match (field.kind.as_str(), field.name.as_str()) {
                ("block", _) => field.value = [here.host, here.block].concat(),
                ("stream", _) => field.value = ITS_VIEW.into(),
                ("key", "session") => field.value = here.session.into(),
                ("key", "host") => field.value = here.host.into(),
                ("key", "block" | "bound_to") | ("keys", _) => field.value = here.block.into(),
                _ if field.value.starts_with(b"{") => {
                    let text = String::from_utf8(field.value.clone()).unwrap();
                    let [host, session, block, _] = &here.texts;
                    let of = "aeaqcaibaeaqcaibaeaqcaibae";
                    let text = text
                        .replace("vkvkvkvkvkvkvkvkvkvkvkvkvi", host)
                        .replace(
                            &format!("\"session\":\"{of}"),
                            &format!("\"session\":\"{session}"),
                        )
                        .replace(of, block);
                    field.value = text.into();
                }
                _ => {}
            }
        }
        self
    }

    /// As it goes to the server: with the view that there is now, and as a
    /// request that was not made before.
    fn now(mut self, stream: u64) -> Vec<u8> {
        for field in &mut self.fields {
            if field.name == "operation" {
                field.value = rand_bytes().into();
            } else if field.kind == "stream" && field.value == ITS_VIEW {
                field.value = stream.to_be_bytes().into();
            }
        }
        self.frame()
    }

    /// It with each of its numbers as each of the odd ones.
    fn odd(&self) -> Vec<Self> {
        let mut all = Vec::new();
        for (at, field) in self.fields.iter().enumerate() {
            let values: Vec<Vec<u8>> = match field.kind.as_str() {
                "u16" => wide(&field.value, 0, 2),
                "u32" => wide(&field.value, 0, 4),
                "u64" | "stream" => wide(&field.value, 0, 8),
                "size" => [(0, 4), (4, 4), (8, 2), (10, 2)]
                    .iter()
                    .flat_map(|(from, width)| wide(&field.value, *from, *width))
                    .collect(),
                _ => odd_texts(&field.value),
            };
            for value in values {
                let mut other = self.clone();
                other.fields[at].value = value;
                all.push(other);
            }
        }
        all
    }
}

/// The number of `width` bytes at `from` as each of the odd ones.
fn wide(value: &[u8], from: usize, width: usize) -> Vec<Vec<u8>> {
    let largest = u64::MAX >> (64 - 8 * width);
    let all = [0, 1, largest / 2, largest / 2 + 1, largest - 1, largest];
    all.iter()
        .map(|odd| {
            let mut value = value.to_vec();
            value[from..from + width].copy_from_slice(&odd.to_be_bytes()[8 - width..]);
            value
        })
        .collect()
}

/// JSON, alone or behind its format, with each of its numbers as each of the
/// odd ones. Nothing for anything else.
fn odd_texts(value: &[u8]) -> Vec<Vec<u8>> {
    let Some(start) = value.iter().position(|byte| *byte == b'{') else {
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&value[start..]) else {
        return Vec::new();
    };
    let behind = |text: &String| [&value[..start], text.as_bytes()].concat();
    odd(text).iter().map(behind).collect()
}

/// Numbers in quotes are names, and stay.
fn odd(text: &str) -> Vec<String> {
    let (mut all, mut is_quoted, mut at) = (Vec::new(), false, 0);
    while let Some(byte) = text.as_bytes().get(at) {
        is_quoted ^= *byte == b'"';
        let digits = text[at..].bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && !is_quoted {
            let (before, after) = (&text[..at], &text[at + digits..]);
            all.extend(ODD.iter().map(|odd| format!("{before}{odd}{after}")));
        }
        at += digits.max(1);
    }
    all
}

fn opaque(format: &str, bytes: &[u8]) -> Vec<u8> {
    let mut all = u16::try_from(format.len()).unwrap().to_be_bytes().to_vec();
    all.extend(format.as_bytes());
    all.extend(bytes);
    all
}

/// Each message about what is there, and those of which one is not enough.
fn messages(here: &Here) -> Vec<Message> {
    let [host, session, block, other] = &here.texts;
    let mut all = Vec::new();
    for message in recorded() {
        let message = message.here(here);
        match message.name.as_str() {
            "VIEW_OPEN" => {
                let mut formats = u16::try_from(VT.len()).unwrap().to_be_bytes().to_vec();
                formats.extend(VT.as_bytes());
                let mut message = message.with("formats", formats);
                // Where a log goes on is not for a screen.
                message.fields.retain(|field| field.name != "after_log");
                all.push(message);
            }
            "INPUT" => all.push(message.with("format", 0_u16.to_be_bytes())),
            "SEND_INPUT" => all.push(message.with("input", opaque(TYPED, b"\n"))),
            "APPLY" => {
                let mut message = message;
                message.fields.retain(|field| field.name != "options");
                let at = json!({"tab": here.tab, "side": "right", "share": 5000});
                for op in [
                    json!({"run_again": {"block": block, "expected": 1}}),
                    json!({"set_divider": {"between": [block, other], "share": 5000}}),
                    json!({"tab_move": {"tab": here.tab, "to": session, "index": 1}}),
                    json!({"place": {"block": other, "at": {"edge": at}}}),
                    json!({"place": {"block": other, "at": {"beside": {"block": block, "side": "right", "share": 5000}}}}),
                    json!({"place": {"block": other, "at": {"new_tab": {"session": session, "index": 1}}}}),
                    json!({"close": {"target": {"block": other}, "undo_for_ms": 1, "only_if_empty": false, "force": false}}),
                    json!({"undo_close": {}}),
                ] {
                    all.push(message.with("op", op.to_string()));
                }
            }
            "BLOCK_READ" | "BLOCK_CALL" => {
                let of = json!({"block": {"host": host, "block": block}});
                let message = message.with("to", of.to_string());
                for (method, format, args) in [
                    ("text", "application/json", json!({"up": 1, "then": 1})),
                    (
                        "GET_SCREEN",
                        "terminal.screen/1",
                        json!({"format": 2, "scrollback": 1, "cells": true}),
                    ),
                ] {
                    let args = opaque(format, args.to_string().as_bytes());
                    all.push(message.with("method", method).with("args", args));
                }
            }
            _ => all.push(message),
        }
    }
    all
}

/// One that looks at the block, and the number of its view.
fn who_looks(server: &Server, here: &Here) -> (Client, u64) {
    let mut client = Client::new(&server.socket());
    let block = here.texts[2].parse().unwrap();
    let stream = client.open_view(block, Some((80, 24)));
    (client, stream.get())
}

#[test]
fn no_number_of_a_client_ends_the_server() {
    let home = tempfile::tempdir().unwrap();
    crate::person::configure(home.path(), STAYS_ENDED).unwrap();
    let server = Server::at(home);
    let mut owner = Client::new(&server.socket());
    let session = session(&mut owner, "work");
    let mut opens = || owner.done(&Request::open_tab(session, None, &OpenTab::of(sh())));
    let (one, other) = (opens(), opens());
    let tab = one.tabs[0].to_string();
    let (block, other) = (made(&one), made(&other));
    let here = Here {
        host: *owner.host.as_bytes(),
        session: *session.as_bytes(),
        block: *block.as_bytes(),
        texts: [
            owner.host.to_string(),
            session.to_string(),
            block.to_string(),
            other.to_string(),
        ],
        tab,
    };
    let seen_now = owner.host_view().server;
    let (mut client, mut stream) = who_looks(&server, &here);
    let mut tried = 0;
    for message in messages(&here) {
        for odd in message.odd() {
            tried += 1;
            if !client.sends(&odd.now(stream)) {
                // What is no message at all ends its own connection.
                (client, stream) = who_looks(&server, &here);
            }
        }
    }
    assert!(tried > 300, "{tried}");
    assert_eq!(Client::new(&server.socket()).host_view().server, seen_now);
}

/// A program with one of each kind of output.
struct Program {
    door: Door,
    ready: Value,
    block: String,
    run: Value,
}

fn register(name: &str) -> Value {
    let mut words = declaration(name);
    let room = &mut words["flavors"][0];
    let output = |name: &str, delivery: &str| {
        json!({
            "name": name, "delivery": delivery, "formats": [VT],
            "watch": {"verbs": ["observe"]},
        })
    };
    room["size"] = json!("cells");
    room["outputs"] = json!([
        output(SCREEN, "stream"),
        output("log", "log"),
        output("now", "snapshot"),
    ]);
    room["events"] = json!([{"name": "rang", "need": {"verbs": ["observe"]}}]);
    room["methods"] = json!([{
        "name": "asks", "effect": "read", "need": {"verbs": ["observe"]}, "timeout_ms": 1000,
    }]);
    json!({"type": "creator_register", "declaration": words})
}

impl Program {
    /// One of a name that no program had before.
    fn new(server: &Server, number: usize) -> Self {
        let mut door = Door::open(&server.socket());
        door.send_line(&register(&format!("acme.rooms{number}")).to_string());
        let ready = door.until_type("creator_ready");
        door.send_line(&announce(&ready, "r", "Numbers", "work"));
        let announced = door.until_type("block_announced");
        door.send_line(&list_done(&ready));
        Self {
            block: block_id(&announced),
            run: announced["answer"]["ok"]["new"]["run"].clone(),
            ready,
            door,
        }
    }

    /// Say this. Whether the server hears more of it.
    fn says(&mut self, line: &str) -> bool {
        // No server knows the second one, and each says so.
        let all = format!("{line}\n{{\"type\":\"is_it_there\"}}\n");
        if self.door.send_bytes(all.as_bytes()).is_err() {
            return false;
        }
        while let Ok(line) = self.door.read_line() {
            let said: Value = serde_json::from_slice(&line).unwrap();
            if said["type"] == "unsupported" && said["what"] == "is_it_there" {
                return true;
            }
        }
        false
    }

    fn about(&self, kind: &str, more: &Value) -> String {
        let mut line = json!({
            "type": kind, "block": self.block, "run": self.run,
            "generation": self.ready["generation"],
        });
        for (name, value) in more.as_object().unwrap() {
            line[name] = value.clone();
        }
        line.to_string()
    }

    /// Everything that it may say with a number in it. Its end comes last.
    fn lines(&self) -> Vec<String> {
        let size = json!({"width": 80, "height": 24, "unit": "cells", "cell": [8, 16]});
        let proc = json!({"pid": 7, "pgid": 7, "start_raw": 99, "boot_id": vec![3; 16]});
        let cut = json!({"format": VT, "after": 3, "size": size, "body": "YQ=="});
        let output = |name: &str, item: Value| json!({"output": name, "item": item});
        let record = json!({"source_seq": 1, "at": 9, "kind": "said", "body": "YQ=="});
        let snapshot = json!({"format": VT, "size": size, "body": "YQ=="});
        let ask = json!({
            "id": "q", "revision": 1, "title": "?", "form": "confirm", "answerable": true,
            "until": 9_000_000_000_000_u64,
        });
        let announced = json!({
            "type": "block_announce", "generation": self.ready["generation"],
            "announce": {"external": "r-more", "flavor": "room", "status": {"progress": {"done": 1, "total": 2}}},
        });
        vec![
            self.about("block_output", &output(SCREEN, json!({"chunk": {"seq": 1, "body": "YQ=="}}))),
            self.about("block_output", &output(SCREEN, json!({"cut": {"why": "resized", "cut": cut}}))),
            self.about("block_output", &output("log", json!({"record": record}))),
            self.about("block_output", &output("now", json!({"snapshot": snapshot}))),
            self.about("block_status", &json!({"progress": {"done": 1, "total": 2}})),
            self.about("block_ask", &ask),
            self.about("block_started", &json!({"proc": proc})),
            self.about("run_resumed", &json!({"proc": proc})),
            json!({"type": "block_result", "request": 1, "answer": {"ok": {"format": "x/1", "bytes": ""}}}).to_string(),
            announced.to_string(),
            self.about("block_failed", &json!({"failed": {"stage": "open", "errno": 2, "why": "no"}})),
            self.about("block_ended", &json!({"outcome": {"exited": {"code": 0}}})),
        ]
    }
}

#[test]
fn no_number_of_a_program_ends_the_server() {
    let server = Server::new();
    let mut owner = Client::new(&server.socket());
    let _work = session(&mut owner, "work");
    let seen_now = owner.host_view().server;
    let mut programs = 0;
    let mut next = || {
        programs += 1;
        Program::new(&server, programs)
    };
    let mut program = next();
    let count = program.lines().len();
    for at in 0..count {
        for n in 0..odd(&program.lines()[at]).len() {
            let line = odd(&program.lines()[at]).swap_remove(n);
            let is_last = at + 1 == count;
            if !program.says(&line) || is_last {
                program = next();
            }
        }
    }

    // The place of a picture that was asked for, and then another one.
    for after in ODD {
        let block = program.block.parse().unwrap();
        let mut looks = Client::new(&server.socket());
        let stream = looks.open_view(block, Some((80, 24)));
        for after in [after, "4"] {
            let asked = program.door.until_type("block_view");
            let cut = format!(
                r#"{{"type":"block_cut","request":{},"answer":{{"ok":{{"format":"{VT}","after":{after},"body":"YQ=="}}}}}}"#,
                asked["request"]
            );
            assert!(program.says(&cut), "{after}");
            looks.look_again(stream);
        }
        program = next();
    }

    for (n, line) in odd(&register("acme.odd").to_string()).iter().enumerate() {
        let mut door = Door::open(&server.socket());
        door.send_line(&line.replace("acme.odd", &format!("acme.odd{n}")));
        door.read_line().unwrap();
    }
    assert_eq!(Client::new(&server.socket()).host_view().server, seen_now);
}
