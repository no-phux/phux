//! Instruction counts for the hot paths of the server.
//!
//! Each is one message from a client: decoded, judged, carried out, and what
//! it leads to written for every client that gets it. Each is counted for the
//! owner and for a guest whose grants are many and narrow, so what asking for
//! rights costs has a budget of its own:
//!
//! - `key2`: a key into a block, and the character that comes back.
//! - `output2`: the same with 20 more clients watching.
//! - `picture2`: a new size, whose picture goes to 20 clients.
//! - `sessions2` and `session2`: the list of sessions, and one of them, with
//!   200 blocks. A client that attaches reads the second.
//! - `commit2`: a change of the records, which have 200 blocks.
//!
//! The bytes on the line have a budget too, up and down: a slow line feels
//! those and no instruction.
//!
//! The block is a line of text that shows what is typed. A terminal costs more
//! for the same rights: `icount` and `terminal_icount` have its part.

#![allow(
    clippy::expect_used,
    clippy::panic,
    missing_docs,
    reason = "callgrind harness"
)]

use std::hint::black_box;
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use iai_callgrind::{library_benchmark, library_benchmark_group, main};
use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::SessionKey;
use phux_core::block::{BlockKey, FlavorRef};
use phux_creator_kit::toy::Echo;
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{self as ask, FromClient};
use phux_server::server::measured::Room;
use serde::Serialize;
use serde::de::DeserializeOwned;

const WATCHERS: usize = 20;
const BLOCKS: usize = 200;
/// Most answers hold the version of the server, which is not as long in each release.
const VERSION: usize = env!("CARGO_PKG_VERSION").len();

#[derive(Clone, Copy)]
enum Who {
    Owner,
    Guest,
}

struct Ready {
    room: Room,
    /// Who is counted, and what they say.
    seat: usize,
    message: Bytes,
    seats: usize,
    _dir: tempfile::TempDir,
}

impl Ready {
    /// The same, and this many bytes go over the lines: `up` for what is said,
    /// `down` for all who hear of it. Fewer is good news: put them here.
    fn goes_with(&mut self, up: usize, down: usize) {
        let said = self.go();
        assert_eq!((self.message.len(), said), (up, down), "bytes on the line");
    }

    /// Have it heard, and write what follows from it to everyone.
    fn go(&mut self) -> usize {
        self.room.hear(self.seat, black_box(&self.message));
        self.room.run();
        let mut bytes = 0;
        for seat in 0..self.seats {
            self.room
                .write(seat, |piece| bytes += black_box(piece).len());
        }
        bytes
    }
}

fn same<T: DeserializeOwned>(of: &impl Serialize) -> T {
    serde_json::from_value(serde_json::to_value(of).expect("json")).expect("the same")
}

fn framed(message: impl Into<FromClient>) -> Bytes {
    let mut frame = BytesMut::new();
    message.into().encode(&mut frame).expect("encoded");
    let whole = phux_protocol::wire::framing::split_frame(&mut frame);
    whole.expect("framing").expect("one frame").freeze()
}

fn change(request: &Request, number: usize) -> Bytes {
    let options = request.options().iter();
    let options = options.map(|one| wire::Opaque::new(&one.format, one.bytes.clone()));
    framed(ask::Apply {
        request_id: 1,
        caller: None,
        operation: wire::OperationId::from_bytes((number as u128 + 1).to_be_bytes()),
        op: Box::new(same(request.op())),
        options: Some(options.collect()),
        asked_by: None,
    })
}

/// A server with some blocks, all in one session, and the owner.
fn with_blocks(count: usize) -> (Ready, SessionKey, Vec<BlockKey>) {
    let dir = tempfile::tempdir().expect("a directory");
    let mut room = Room::new(dir.path(), Arc::new(Echo::default())).expect("a server");
    let owner = room.join(None).expect("the owner");
    let session = room.look(phux_core::block::Model::intake);
    for number in 0..count {
        let made_by = FlavorRef {
            creator: "toy.echo".parse().expect("a name"),
            flavor: Echo::flavor(),
            base: None,
            from: None,
        };
        let opening = Opening::new(made_by, Echo::options("hello "));
        let open = Request::open_tab(session, None, &OpenTab::of(opening));
        room.hear(owner, &change(&open, number));
        room.run();
        room.write(owner, |_| {});
    }
    let blocks: Vec<_> = room.look(|model| model.blocks().map(|block| block.key).collect());
    assert_eq!(blocks.len(), count, "each was opened");
    let ready = Ready {
        room,
        seat: owner,
        message: Bytes::new(),
        seats: 1,
        _dir: dir,
    };
    (ready, session, blocks)
}

impl Who {
    /// What the owner gets, or a guest, who is told the grants and shown less.
    const fn of(self, owner: usize, guest: usize) -> usize {
        match self {
            Self::Owner => owner,
            Self::Guest => guest,
        }
    }

    /// Let one in. What a guest has here is one of eight grants, on `at`.
    fn joins(self, ready: &mut Ready, at: &str) -> usize {
        let elsewhere = (1_u128..8).map(|other| {
            let key = SessionKey::from_bytes(other.to_be_bytes());
            format!("observe,input@session:{key}")
        });
        let grants: Vec<_> = elsewhere
            .chain([format!("inventory,observe,input,bind,organize@{at}")])
            .collect();
        let grants: Vec<_> = grants.iter().map(String::as_str).collect();
        let scopes = matches!(self, Self::Guest).then_some(&grants[..]);
        ready.seats += 1;
        ready.room.join(scopes).expect("a client")
    }

    /// Let one in who watches this block.
    fn watches(self, ready: &mut Ready, block: BlockKey) -> usize {
        let seat = self.joins(ready, &format!("resource:{block}"));
        let host = ready.room.look(phux_core::block::Model::host);
        let open = ask::ViewOpen {
            request_id: 1,
            caller: None,
            block: wire::BlockRef {
                host: wire::HostKey::from_bytes(*host.as_bytes()),
                block: wire::BlockKey::from_bytes(*block.as_bytes()),
            },
            output: "screen".to_owned(),
            formats: vec!["text/plain".to_owned()],
            size: None,
            after_log: None,
            after_run: None,
            after: None,
            only_looks: None,
            up: None,
            answers: None,
            scale: None,
            gives_way: None,
            asked_by: None,
        };
        ready.room.hear(seat, &framed(open));
        ready.room.run();
        seat
    }
}

/// The first view of a client.
const VIEW: StreamId = match StreamId::new(1) {
    Some(stream) => stream,
    None => panic!("1 is a stream"),
};

fn key() -> Bytes {
    framed(ask::Input {
        stream: VIEW,
        seq: 1,
        act: wire::Act::Typed,
        format: 0,
        bytes: wire::Data(Bytes::from_static(b"a")),
    })
}

/// Someone who has typed into a block that so many others watch.
fn typing(who: Who, others: usize) -> Ready {
    let (mut ready, _, blocks) = with_blocks(1);
    ready.seat = who.watches(&mut ready, blocks[0]);
    for _ in 0..others {
        who.watches(&mut ready, blocks[0]);
    }
    ready.message = key();
    for _ in 0..3 {
        ready.go();
    }
    ready.goes_with(40, 38 * (others + 1));
    ready
}

fn setup_key(who: Who) -> Ready {
    typing(who, 0)
}

fn setup_output(who: Who) -> Ready {
    typing(who, WATCHERS)
}

fn setup_picture(who: Who) -> Ready {
    let mut ready = typing(who, WATCHERS - 1);
    for width in [90, 80] {
        ready.message = framed(ask::Resize {
            stream: VIEW,
            size: wire::Size {
                unit: wire::SizeUnit::Cells.into(),
                width,
                height: 24,
                cell: None,
            },
            scale: None,
        });
        if width == 90 {
            ready.goes_with(36, 133 * WATCHERS);
        }
    }
    ready
}

fn setup_sessions(who: Who) -> Ready {
    let (mut ready, session, _) = with_blocks(BLOCKS);
    ready.seat = who.joins(&mut ready, &format!("session:{session}"));
    ready.message = framed(ask::HostRead {
        request_id: 1,
        caller: None,
        asked_by: None,
    });
    ready.goes_with(12, who.of(6_811, 6_589) + VERSION);
    ready
}

fn setup_session(who: Who) -> Ready {
    let (mut ready, session, _) = with_blocks(BLOCKS);
    ready.seat = who.joins(&mut ready, &format!("session:{session}"));
    ready.message = framed(ask::SessionRead {
        request_id: 1,
        caller: None,
        session: wire::SessionKey::from_bytes(*session.as_bytes()),
        host: None,
        name: None,
        asked_by: None,
    });
    ready.goes_with(31, who.of(249_958, 242_949) + VERSION);
    ready
}

fn setup_commit(who: Who) -> Ready {
    let (mut ready, session, _) = with_blocks(BLOCKS);
    ready.seat = who.joins(&mut ready, &format!("session:{session}"));
    for (number, name) in [(1, "first"), (2, "other")] {
        let rename = Request::rename_session(session, name.to_owned());
        ready.message = change(&rename, BLOCKS + number);
        if number == 1 {
            ready.goes_with(111, who.of(444, 435) + VERSION);
            let now = ready
                .room
                .look(|model| model.session(session).map(|it| it.name.clone()));
            assert_eq!(now.as_deref(), Some(name), "and done");
        }
    }
    ready
}

// Each gives back what it had, so that nothing is counted of its end.

#[library_benchmark]
#[bench::owner(args = (Who::Owner), setup = setup_key)]
#[bench::guest(args = (Who::Guest), setup = setup_key)]
fn key2(mut ready: Ready) -> Ready {
    ready.go();
    ready
}

#[library_benchmark]
#[bench::owner(args = (Who::Owner), setup = setup_output)]
#[bench::guest(args = (Who::Guest), setup = setup_output)]
fn output2(mut ready: Ready) -> Ready {
    ready.go();
    ready
}

#[library_benchmark]
#[bench::owner(args = (Who::Owner), setup = setup_picture)]
#[bench::guest(args = (Who::Guest), setup = setup_picture)]
fn picture2(mut ready: Ready) -> Ready {
    ready.go();
    ready
}

#[library_benchmark]
#[bench::owner(args = (Who::Owner), setup = setup_sessions)]
#[bench::guest(args = (Who::Guest), setup = setup_sessions)]
fn sessions2(mut ready: Ready) -> Ready {
    ready.go();
    ready
}

#[library_benchmark]
#[bench::owner(args = (Who::Owner), setup = setup_session)]
#[bench::guest(args = (Who::Guest), setup = setup_session)]
fn session2(mut ready: Ready) -> Ready {
    ready.go();
    ready
}

#[library_benchmark]
#[bench::owner(args = (Who::Owner), setup = setup_commit)]
#[bench::guest(args = (Who::Guest), setup = setup_commit)]
fn commit2(mut ready: Ready) -> Ready {
    ready.go();
    ready
}

library_benchmark_group!(
    name = server;
    benchmarks = key2, output2, picture2, sessions2, session2, commit2
);

main!(library_benchmark_groups = server);
