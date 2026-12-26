use std::time::Duration;

use bytes::{Bytes, BytesMut};
use phux_core::actor::PrincipalKind;
use phux_core::block::{BlockKey, CreatorGeneration, RunId};
use phux_core::{FreshKeys as _, InstanceId};
use phux_protocol::ids::StreamId;
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::{EndWhy, ToClient};
use phux_protocol::wire::framing::split_frame;
use phux_resource::creator::{
    Body, Cut, Delivery, Item, Need, NewSnapshot, OutputSpec, RunAt, Tag,
};
use tokio::task::LocalSet;
use tokio_util::sync::CancellationToken;

use super::{BEHIND_BYTES, COMES_WITHIN, Held, Pace, State, View, ViewId};
use crate::creators::Registry;
use crate::edge2::Viewer;
use crate::server2::client::{Client, Out, Written};
use crate::server2::first::First;
use crate::server2::host::{Host, owner};
use crate::server2::keep::Stored;
use crate::server2::rest::Rest;
use crate::state::{OsKeys, now_stamp};

mod walk;

type Tested = Result<(), Box<dyn std::error::Error>>;

fn held(from: Option<u64>, chunks: &[u64]) -> Held {
    let mut held = Held {
        from,
        ..Held::default()
    };
    for seq in chunks {
        held.keep(*seq, Body::default());
    }
    held
}

fn seqs<'a>(chunks: impl IntoIterator<Item = &'a (u64, Body)>) -> Vec<u64> {
    chunks.into_iter().map(|(seq, _)| *seq).collect()
}

#[test]
fn who_was_following_gets_what_a_picture_stands_for_first() {
    let mut following = held(Some(3), &[4, 5, 6]);
    assert_eq!(seqs(&following.before(5)), [4, 5]);
    assert_eq!(seqs(&following.chunks), [6]);
}

#[test]
fn who_was_not_there_gets_only_the_picture() {
    for mut other in [held(None, &[4, 5, 6]), held(Some(2), &[4, 5, 6])] {
        assert_eq!(seqs(&other.before(5)), [0; 0]);
        assert_eq!(seqs(&other.chunks), [6]);
    }
}

#[test]
fn a_picture_waits_for_what_it_stands_for() {
    assert!(held(Some(3), &[4]).is_early(5));
    assert!(!held(Some(3), &[4, 5]).is_early(5));
    assert!(!held(Some(3), &[]).is_early(3));
    assert!(!held(None, &[]).is_early(5));
}

const AT: RunAt = RunAt {
    block: BlockKey::from_bytes([7; 16]),
    run: RunId(1),
    generation: CreatorGeneration(1),
};

fn cut(after: u64) -> Result<Cut, Box<dyn std::error::Error>> {
    Ok(Cut {
        format: Tag::new("terminal.vt/1")?,
        size: None,
        after,
        leaves_out: false,
        body: Bytes::from_static(b"picture").into(),
    })
}

/// A server with one client whose view has chunk 3, waits for the picture it
/// asked for first, and got chunk 4 meanwhile. The picture after chunk 6 is
/// drawn, and nothing more comes by itself.
struct Waiting {
    host: Host,
    id: ViewId,
    written: Written,
    _dir: tempfile::TempDir,
}

fn a_host() -> Result<(tempfile::TempDir, Host), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let opened = crate::server2::open(&dir.path().join("store"), now_stamp())?;
    let stored = Stored::new(opened.store, opened.journal_seq);
    let server = InstanceId::from_bytes(OsKeys.fresh());
    let rest = Rest::new(InstanceId::from_bytes([7; 16]));
    let registry = Registry::new(opened.model, stored, rest, server, Box::new(OsKeys));
    let registry = registry.map_err(|why| why.to_string())?;
    let host = Host::new(
        registry,
        server,
        "test".to_owned(),
        First::new(phux_config::FirstSession::default(), "/bin/sh".to_owned()),
        Vec::new(),
        crate::server2::JUDGES_WITHIN,
        crate::server2::handover::Door::new(None).0,
    );
    Ok((dir, host))
}

fn a_client(id: u32, out: Out) -> Client {
    Client {
        id,
        name: "test".to_owned(),
        platform: None,
        sees: Viewer::owner(),
        may: Verbs::ALL,
        calls: 0,
        kind: PrincipalKind::Human,
        caller: owner(),
        chunk: 1024,
        wants: wire::Subscription::default(),
        streams: 1,
        out,
        gone: CancellationToken::new(),
    }
}

impl Waiting {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let (dir, host) = a_host()?;
        let (out, written) = Out::new();
        let id = (1, StreamId::new(1).ok_or("no stream")?);
        let client = a_client(1, out);
        let view = View {
            block: AT.block,
            run: AT.run,
            output: Tag::new("screen")?,
            format: Tag::new("terminal.vt/1")?,
            input: Vec::new(),
            looks: false,
            cuts: 1,
            state: State::Waits(Held {
                asked: 1,
                ..held(Some(3), &[4])
            }),
            pace: None,
            turn: 0,
            missed: false,
            up: None,
            ending: None,
        };
        let drawn = cut(6)?;
        host.with(|server, _| {
            server.clients.insert(1, client);
            server.views.all.insert(id, view);
            server.drawn(id, 1, Some(Ok(drawn)));
        });
        Ok(Self {
            host,
            id,
            written,
            _dir: dir,
        })
    }

    fn says(&self, item: &Item) -> Tested {
        let screen = Tag::new("screen")?;
        self.host
            .with(|server, _| server.put_out(AT, &screen, item));
        Ok(())
    }

    /// An output that shows only its newest puts this out.
    fn shows(&self, body: Vec<u8>) -> Tested {
        let spec = OutputSpec {
            name: Tag::new("screen")?,
            delivery: Delivery::Snapshot,
            formats: vec![Tag::new("terminal.vt/1")?],
            watch: Need::of(&[Verb::Observe]),
        };
        let newest = Item::Snapshot(NewSnapshot {
            format: Tag::new("terminal.vt/1")?,
            size: None,
            body: body.into(),
        });
        self.host.with(|server, _| {
            let heard = server.registry.around_mut().replace(AT, &spec, newest);
            heard.map(|_| server.renewed(AT, &spec.name))
        })?;
        Ok(())
    }

    /// The views that were sent the newest since the last time.
    fn shown_to(&mut self) -> Result<Vec<u64>, Box<dyn std::error::Error>> {
        let streams = self.messages()?.into_iter().filter_map(|message| {
            let ToClient::CutBegin(newest) = message else {
                return None;
            };
            Some(newest.stream.get())
        });
        Ok(streams.collect())
    }

    fn messages(&mut self) -> Result<Vec<ToClient>, Box<dyn std::error::Error>> {
        let mut messages = Vec::new();
        let mut bytes = BytesMut::new();
        while self.written.pull(&mut bytes) {}
        while let Some(frame) = split_frame(&mut bytes)? {
            let frame = frame.freeze();
            let wire::FromServer::Client(message) = wire::FromServer::decode(&frame)? else {
                return Err("that is for creators".into());
            };
            messages.push(message);
        }
        Ok(messages)
    }

    /// What the client was sent since the last time.
    fn sent(&mut self) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut sent = Vec::new();
        for message in self.messages()? {
            sent.push(match message {
                ToClient::Output(output) => format!("chunk {}", output.seq),
                ToClient::CutBegin(cut) => format!("picture after {}", cut.after),
                ToClient::CutChunk(_) => continue,
                ToClient::CutReady(_) => "ready".to_owned(),
                ToClient::ViewEnd(end) => format!("{:?} at {:?}", end.why, end.last),
                other => format!("{other:?}"),
            });
        }
        Ok(sent)
    }
}

/// Another view of what `of` shows.
fn like(of: &View, state: State) -> View {
    View {
        block: of.block,
        run: of.run,
        output: of.output.clone(),
        format: of.format.clone(),
        input: Vec::new(),
        looks: false,
        cuts: 0,
        state,
        pace: None,
        turn: 0,
        missed: false,
        up: None,
        ending: None,
    }
}

/// A client that reads slowly gets the newest of what shows only that, and
/// nothing between. The last one is still shown when its run ends.
#[tokio::test(start_paused = true)]
async fn what_shows_its_newest_skips_those_between() -> Tested {
    let shows = async {
        let mut waiting = Waiting::new()?;
        waiting.host.with(|server, _| {
            if let Some(view) = server.views.all.get_mut(&waiting.id) {
                view.state = State::Shows(0);
            }
        });
        for _ in 0..20 {
            waiting.shows(vec![0; 3 * BEHIND_BYTES])?;
        }
        assert_eq!(waiting.sent()?, ["picture after 1", "ready"]);
        waiting.written.wrote(3 * BEHIND_BYTES + 1024);
        waiting.host.with(|server, _| server.caught_up(1));
        assert_eq!(waiting.sent()?, ["picture after 20", "ready"]);
        waiting.written.wrote(3 * BEHIND_BYTES + 1024);
        let ended = EndWhy::RunEnded;
        waiting
            .host
            .with(|server, _| server.end_views(AT.block, Some(AT.run), ended));
        assert_eq!(waiting.sent()?, ["RunEnded at Some(20)"]);
        Ok(())
    };
    LocalSet::new().run_until(shows).await
}

/// Of what a client did not say it has shown two are on their way, whatever
/// it reads: they may lie in a line, or nobody sees them. The last picture
/// of a run comes all the same.
#[tokio::test(start_paused = true)]
async fn a_picture_waits_for_the_client_to_show_those_before() -> Tested {
    let paced = async {
        let mut waiting = Waiting::new()?;
        waiting.host.with(|server, _| {
            if let Some(view) = server.views.all.get_mut(&waiting.id) {
                view.state = State::Shows(0);
                view.cuts = 0;
                view.pace = Some(Pace::new());
            }
        });
        let mut sent = Vec::new();
        for _ in 0..5 {
            waiting.shows(vec![0; 10])?;
            sent.extend(waiting.sent()?);
            waiting.written.wrote(100);
            waiting.host.with(|server, _| server.caught_up(1));
        }
        assert_eq!(
            sent,
            ["picture after 1", "ready", "picture after 2", "ready"]
        );
        // One it never got, and one it has.
        waiting.host.with(|server, _| server.shown(waiting.id, 7));
        assert_eq!(waiting.sent()?, [""; 0]);
        waiting.host.with(|server, _| server.shown(waiting.id, 1));
        assert_eq!(waiting.sent()?, ["picture after 5", "ready"]);
        waiting.written.wrote(100);
        waiting.shows(vec![0; 10])?;
        assert_eq!(waiting.sent()?, [""; 0]);
        let ended = EndWhy::RunEnded;
        waiting
            .host
            .with(|server, _| server.end_views(AT.block, Some(AT.run), ended));
        let last = ["picture after 6", "ready", "RunEnded at Some(6)"];
        assert_eq!(waiting.sent()?, last);
        Ok(())
    };
    LocalSet::new().run_until(paced).await
}

/// Two that change all the time are sent in turn, one at a time, so that
/// neither keeps the other or what is typed from the client.
#[tokio::test(start_paused = true)]
async fn what_shows_its_newest_takes_turns() -> Tested {
    let turns = async {
        let mut waiting = Waiting::new()?;
        waiting.host.with(|server, _| -> Tested {
            let mut one = server.views.all.remove(&waiting.id).ok_or("no view")?;
            one.state = State::Shows(0);
            let two = like(&one, State::Shows(0));
            server.views.all.insert(waiting.id, one);
            let second = StreamId::new(2).ok_or("no stream")?;
            server.views.all.insert((1, second), two);
            Ok(())
        })?;
        let mut streams = Vec::new();
        for _ in 0..4 {
            waiting.shows(vec![0; 100])?;
            streams.push(waiting.shown_to()?);
            waiting.written.wrote(200);
            waiting.host.with(|server, _| server.caught_up(1));
        }
        assert_eq!(streams, [[1], [2], [1], [2]]);
        Ok(())
    };
    LocalSet::new().run_until(turns).await
}

/// What always has a new picture does not take the line from a view that was
/// behind while the picture for that is drawn.
#[tokio::test(start_paused = true)]
async fn a_large_picture_gets_its_turn_beside_what_always_changes() -> Tested {
    let beside = async {
        let mut waiting = Waiting::new()?;
        waiting.sent()?;
        let tile = (1, StreamId::new(2).ok_or("no stream")?);
        waiting.host.with(|server, _| {
            let of = &server.views.all[&waiting.id];
            let view = View {
                turn: 7,
                ..like(of, State::Shows(0))
            };
            server.views.all.insert(tile, view);
        });
        // A creator that never drew anything holds nobody up.
        waiting.shows(vec![0; 100])?;
        assert_eq!(waiting.shown_to()?, [2]);
        waiting.written.wrote(200);
        waiting.host.with(|server, _| {
            let view = server.views.all.get_mut(&waiting.id);
            view.map(|view| view.missed = true)
        });
        let large = Cut {
            body: vec![0; 3 * BEHIND_BYTES].into(),
            ..cut(6)?
        };
        waiting.shows(vec![0; 3 * BEHIND_BYTES])?;
        assert_eq!(waiting.shown_to()?, [0; 0]);
        waiting
            .host
            .with(|server, _| server.cut(waiting.id, &large));
        assert_eq!(waiting.sent()?, ["chunk 4", "picture after 6", "ready"]);
        waiting.written.wrote(4 * BEHIND_BYTES);
        waiting.host.with(|server, _| server.caught_up(1));
        assert_eq!(waiting.sent()?, ["picture after 2", "ready"]);
        Ok(())
    };
    LocalSet::new().run_until(beside).await
}

/// One that reads nothing is held one large picture, however many come, and
/// gets the newest once it has read that.
#[tokio::test(start_paused = true)]
async fn pictures_do_not_pile_up() -> Tested {
    let pile = async {
        let mut waiting = Waiting::new()?;
        for after in 9..29 {
            let why = phux_resource::creator::CutWhy::Resized;
            let cut = Cut {
                body: vec![0; 3 * BEHIND_BYTES].into(),
                ..cut(after)?
            };
            waiting.says(&Item::Cut { why, cut })?;
        }
        assert_eq!(waiting.sent()?, ["chunk 4", "picture after 9", "ready"]);
        // Only a picture waits after this one, so it goes on.
        let mut waiting = Waiting::new()?;
        let why = phux_resource::creator::CutWhy::Resized;
        let cut = Cut {
            body: vec![0; 3 * BEHIND_BYTES].into(),
            ..cut(9)?
        };
        waiting.says(&Item::Cut { why, cut })?;
        let body = Body::default();
        waiting.says(&Item::Chunk { seq: 10, body })?;
        let all = ["chunk 4", "picture after 9", "ready", "chunk 10"];
        assert_eq!(waiting.sent()?, all);
        Ok(())
    };
    LocalSet::new().run_until(pile).await
}

/// A view that is opened while a large picture of another is on its way gets
/// its own small one, and what is typed, before the rest of that.
#[tokio::test(start_paused = true)]
async fn a_small_picture_does_not_wait_for_a_large_one() -> Tested {
    let paced = async {
        let mut waiting = Waiting::new()?;
        waiting.sent()?;
        let why = phux_resource::creator::CutWhy::Resized;
        let large = Cut {
            body: vec![0; 3 * BEHIND_BYTES].into(),
            ..cut(9)?
        };
        waiting.says(&Item::Cut { why, cut: large })?;
        let beside = (1, StreamId::new(2).ok_or("no stream")?);
        let (small, key) = (cut(9)?, Body::default());
        waiting.host.with(|server, _| {
            let of = &server.views.all[&waiting.id];
            let view = like(of, State::Waits(held(None, &[])));
            server.views.all.insert(beside, view);
            server.cut(beside, &small);
            server.chunk(beside, 10, &key);
        });
        let first = [
            "chunk 4",
            "picture after 9",
            "picture after 9",
            "ready",
            "chunk 10",
        ];
        assert_eq!(waiting.sent()?, [&first[..], &["ready"]].concat());
        Ok(())
    };
    LocalSet::new().run_until(paced).await
}

/// A small picture that comes after a large one of another view goes out after
/// one part of that, and the key behind it after the next.
#[test]
fn pictures_take_turns() -> Tested {
    let (out, mut written) = Out::new();
    let [large, small] = [1, 2].map(StreamId::new);
    let (large, small) = (large.ok_or("no stream")?, small.ok_or("no stream")?);
    let part = |stream, index| wire::server::CutChunk {
        stream,
        cut: 1,
        index,
        bytes: wire::Data(Bytes::from_static(b"part")),
    };
    for index in 0..4 {
        out.say_picture(part(large, index));
    }
    out.say_picture(part(small, 0));
    out.say(wire::server::CutReady {
        stream: small,
        cut: 1,
    });
    let mut bytes = BytesMut::new();
    let mut streams = Vec::new();
    while written.pull(&mut bytes) {
        while let Some(frame) = split_frame(&mut bytes)? {
            streams.push(match wire::FromServer::decode(&frame.freeze())? {
                wire::FromServer::Client(ToClient::CutChunk(chunk)) => chunk.stream.get(),
                wire::FromServer::Client(ToClient::CutReady(ready)) => ready.stream.get(),
                other => return Err(format!("{other:?}").into()),
            });
        }
    }
    assert_eq!(streams, [1, 2, 1, 2, 1, 1]);
    Ok(())
}

async fn soon() {
    tokio::time::sleep(COMES_WITHIN + Duration::from_millis(1)).await;
}

#[tokio::test(start_paused = true)]
async fn a_picture_comes_though_what_it_waits_for_is_lost() -> Tested {
    let lost = async {
        let mut waiting = Waiting::new()?;
        assert_eq!(waiting.sent()?, [""; 0]);
        soon().await;
        assert_eq!(waiting.sent()?, ["chunk 4", "picture after 6", "ready"]);
        // It goes on from there, and what comes late after all is in it.
        for seq in [6, 7] {
            let body = Body::default();
            waiting.says(&Item::Chunk { seq, body })?;
        }
        assert_eq!(waiting.sent()?, ["chunk 7"]);
        Ok(())
    };
    LocalSet::new().run_until(lost).await
}

#[tokio::test(start_paused = true)]
async fn a_picture_comes_once_with_what_it_waits_for() -> Tested {
    let comes = async {
        let mut waiting = Waiting::new()?;
        for seq in [5, 6] {
            let body = Body::default();
            waiting.says(&Item::Chunk { seq, body })?;
        }
        let all = ["chunk 4", "chunk 5", "chunk 6", "picture after 6", "ready"];
        assert_eq!(waiting.sent()?, all);
        soon().await;
        assert_eq!(waiting.sent()?, [""; 0]);

        // A picture for everyone takes its place.
        let mut waiting = Waiting::new()?;
        let why = phux_resource::creator::CutWhy::Restarted;
        waiting.says(&Item::Cut { why, cut: cut(9)? })?;
        assert_eq!(waiting.sent()?, ["chunk 4", "picture after 9", "ready"]);
        soon().await;
        assert_eq!(waiting.sent()?, [""; 0]);
        Ok(())
    };
    LocalSet::new().run_until(comes).await
}

#[tokio::test(start_paused = true)]
async fn a_view_can_end_while_its_picture_waits() -> Tested {
    let ends = async {
        // The program ends: its last picture is still shown.
        let mut waiting = Waiting::new()?;
        let ended = EndWhy::RunEnded;
        waiting
            .host
            .with(|server, _| server.end_views(AT.block, Some(AT.run), ended));
        let last = ["chunk 4", "picture after 6", "ready", "RunEnded at Some(6)"];
        assert_eq!(waiting.sent()?, last);
        soon().await;
        assert_eq!(waiting.sent()?, [""; 0]);

        // The client closes it.
        let mut waiting = Waiting::new()?;
        let id = waiting.id;
        waiting
            .host
            .with(|server, _| server.end_view(id, EndWhy::Asked, None));
        assert_eq!(waiting.sent()?, ["Asked at None"]);
        soon().await;
        assert_eq!(waiting.sent()?, [""; 0]);
        Ok(())
    };
    LocalSet::new().run_until(ends).await
}
