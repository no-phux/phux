//! A block of a kind that phux never heard of, whose output shows only its
//! newest.

use std::sync::Arc;
use std::thread::JoinHandle;

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{BlockKey, CloseTarget, FlavorRef};
use phux_core::{OperationId, SessionKey};
use phux_creator_kit::toy::Board;
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::{BlockCall, Target, ViewOpen};
use phux_protocol::v2::server::{DeliveryKind, EndWhy, Failed, Failure, Snapshot, ToClient};
use phux_protocol::v2::{self as wire};
use phux_server::server2::{JUDGES_WITHIN, SOCKET};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

use crate::asks::run;
use crate::client::{Client, rand_bytes, same};
use crate::life::{made, session};

const BITMAP: &str = "toy.bitmap/1";

/// A server that also has the creator `toy.board`, and a board on it.
struct Here {
    home: TempDir,
    stop: CancellationToken,
    thread: Option<JoinHandle<()>>,
    session: SessionKey,
    board: BlockKey,
}

impl Drop for Here {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(thread) = self.thread.take() {
            let ended = thread.join();
            assert!(ended.is_ok() || std::thread::panicking());
        }
    }
}

impl Here {
    fn new() -> (Self, Client) {
        let home = tempfile::tempdir().unwrap();
        let stop = CancellationToken::new();
        let (dir, stops) = (home.path().join("two"), stop.clone());
        let thread =
            std::thread::spawn(move || run(dir, Arc::new(Board::default()), stops, JUDGES_WITHIN));
        let mut client = Client::new(&home.path().join("two").join(SOCKET));
        let session = session(&mut client, "work");
        let flavor = FlavorRef {
            creator: "toy.board".parse().unwrap(),
            flavor: Board::flavor(),
            from: None,
            base: None,
        };
        let board = Opening::new(flavor, Board::options("one"));
        let open = Request::open_tab(session, None, &OpenTab::of(board));
        let here = Self {
            home,
            stop,
            thread: Some(thread),
            session,
            board: made(&client.done(&open)),
        };
        (here, client)
    }

    fn joined(&self) -> Client {
        let mut client = Client::new(&self.home.path().join("two").join(SOCKET));
        client.watch(self.session);
        client
    }

    fn at(&self, client: &Client) -> wire::BlockRef {
        wire::BlockRef {
            host: same(&client.host),
            block: same(&self.board),
        }
    }

    /// Look at whatever there is of the board, in one of these formats.
    fn look(&self, client: &mut Client, formats: &[&str]) -> Result<StreamId, Failed> {
        let block = self.at(client);
        let opened = client.ask(|request_id| {
            let open = ViewOpen {
                request_id,
                caller: None,
                block,
                output: String::new(),
                formats: formats.iter().map(|&one| one.to_owned()).collect(),
                size: None,
                after_log: None,
                after_run: None,
                after: None,
                only_looks: None,
                asked_by: None,
            };
            open.into()
        })?;
        let ToClient::ViewOpened(opened) = opened else {
            panic!("that is no answer: {opened:?}");
        };
        assert_eq!(opened.delivery, DeliveryKind::Snapshot);
        assert_eq!(opened.format, BITMAP);
        Ok(opened.stream)
    }

    fn draw(&self, client: &mut Client, stroke: &str) {
        let block = self.at(client);
        let args = Board::stroke(stroke);
        let drawn = client.ask(|request_id| {
            let call = BlockCall {
                request_id,
                caller: None,
                to: Box::new(Target::Block(block)),
                method: "draw".to_owned(),
                args: wire::Opaque::new(&args.format, args.bytes),
                operation: same(&OperationId::from_bytes(rand_bytes())),
                confirm: None,
                within_ms: None,
                asked_by: None,
            };
            call.into()
        });
        drawn.unwrap();
    }
}

/// The next picture of a view.
fn shown(client: &mut Client, view: StreamId) -> Snapshot {
    client.until("a picture", |client| !client.newest.is_empty());
    let newest = client.newest.pop_front().unwrap();
    assert_eq!(newest.stream, view);
    assert_eq!(newest.format.as_str(), BITMAP);
    newest
}

#[test]
fn a_kind_nobody_heard_of_is_shown_to_who_can_draw_it() {
    let (here, mut client) = Here::new();
    // Who can't is told what it would take, and shows its name.
    let no = here.look(&mut client, &["image/png"]).unwrap_err();
    assert_eq!(no.outcome, Failure::NoFormat.into());
    assert!(no.message.contains(BITMAP), "{}", no.message);

    let view = here.look(&mut client, &["image/png", BITMAP]).unwrap();
    let first = shown(&mut client, view);
    assert_eq!(&first.body.0[..], b"one");
    here.draw(&mut client, "+two");
    // One picture may be cut before the stroke is in it.
    let second = loop {
        let newest = shown(&mut client, view);
        if newest.body.0.ends_with(b"two") {
            break newest;
        }
    };
    assert!(second.version > first.version);

    // Whoever comes later gets the newest at once.
    let mut late = here.joined();
    let view = here.look(&mut late, &[BITMAP]).unwrap();
    assert_eq!(shown(&mut late, view).body, second.body);
}

#[test]
fn a_kind_nobody_heard_of_is_closed_like_any_other() {
    let (here, mut client) = Here::new();
    let view = here.look(&mut client, &[BITMAP]).unwrap();
    shown(&mut client, view);
    client.done(&Request::close(CloseTarget::Block(here.board), 0));
    client.until("an end", |client| client.views.contains_key(&view));
    let end = client.views[&view].end;
    assert!(
        matches!(end, Some(EndWhy::RunEnded | EndWhy::BlockGone)),
        "{end:?}"
    );
}
