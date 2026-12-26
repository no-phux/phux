//! A block of a kind that phux never heard of, whose output shows only its
//! newest.

use std::sync::Arc;
use std::thread::JoinHandle;

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{BlockKey, CloseTarget, FlavorRef, PlaceAt, Side, TabKey};
use phux_core::{OperationId, SessionKey};
use phux_creator_kit::toy::Board;
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::{AskAnswer, BlockCall, Target, ViewOpen};
use phux_protocol::v2::server::{DeliveryKind, EndWhy, Failed, Failure, ToClient};
use phux_protocol::v2::{self as wire, Open, Private, Reply, Verdict};
use phux_server::server2::{JUDGES_WITHIN, SOCKET};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

use crate::cli::phux_at;
use crate::client::{Client, Newest, rand_bytes, same};
use crate::life::{made, session, sh};
use crate::server::run;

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
                up: None,
                answers: None,
                scale: None,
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

/// Say yes to what the board asks.
fn agree(here: &Here, client: &mut Client) {
    let asked = |client: &Client| {
        let live = client.mirror.view().unwrap().live_of(here.board);
        live.and_then(|live| live.asks.first().cloned())
    };
    client.until("it asks", |client| asked(client).is_some());
    let ask = asked(client).unwrap();
    let block = here.at(client);
    let answered = client.ask(|request_id| {
        let answer = AskAnswer {
            request_id,
            caller: None,
            block,
            ask: same(&ask.id),
            revision: ask.revision,
            operation: same(&OperationId::from_bytes(rand_bytes())),
            reply: Box::new(Private(Open::Known(Reply::Confirm(true)))),
            asked_by: None,
        };
        answer.into()
    });
    let Ok(ToClient::Answered(answered)) = answered else {
        panic!("that is no answer: {answered:?}");
    };
    assert_eq!(answered.verdict, Verdict::Taken);
    client.until("it asks no more", |client| asked(client).is_none());
}

/// The next picture of a view.
fn shown(client: &mut Client, view: StreamId) -> Newest {
    client.until("a picture", |client| !client.newest.is_empty());
    let newest = client.newest.pop_front().unwrap();
    assert_eq!(newest.stream, view);
    assert_eq!(newest.format, BITMAP);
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
    assert_eq!(first.body, b"one");
    here.draw(&mut client, "+two");
    // One picture may be cut before the stroke is in it.
    let second = loop {
        let newest = shown(&mut client, view);
        if newest.body.ends_with(b"two") {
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
    client.until("an end", |client| client.views[&view].end.is_some());
    let end = client.views[&view].end;
    assert!(
        matches!(end, Some(EndWhy::RunEnded | EndWhy::BlockGone)),
        "{end:?}"
    );
}

/// The tab a block is in, and all that share its spot there.
fn spot(client: &Client, block: BlockKey) -> Option<(TabKey, Vec<BlockKey>)> {
    let view = client.mirror.view()?;
    let tab = view.tab(view.tab_of(block)?)?;
    let mut stacks = tab.layout.leaves().into_iter();
    let stack = stacks.find(|stack| stack.blocks().contains(&block))?;
    Some((tab.key, stack.blocks().to_vec()))
}

fn name(client: &Client, block: BlockKey) -> Option<&str> {
    client.mirror.view()?.block(block)?.name.as_deref()
}

/// It has no size in cells, nothing to type into and a format of its own.
/// What a person does with a terminal they do with it, beside one.
#[test]
fn a_kind_nobody_heard_of_is_a_tile_like_any_other() {
    let (here, mut client) = Here::new();
    let board = here.board;
    let beside = PlaceAt::Beside {
        block: board,
        side: Side::Right,
        share: None,
    };
    let shell = made(&client.done(&Request::open(&sh(), beside, None)));
    client.until("a split", |client| {
        let (one, two) = (spot(client, board), spot(client, shell));
        one.zip(two)
            .is_some_and(|(one, two)| one.0 == two.0 && one.1 != two.1)
    });

    client.done(&Request::place(board, PlaceAt::Stack { with: shell }));
    client.until("a stack", |client| {
        spot(client, board) == spot(client, shell)
    });
    let alone = PlaceAt::NewTab {
        session: here.session,
        index: None,
        name: None,
    };
    client.done(&Request::place(board, alone));
    client.until("a tab of its own", |client| {
        let (one, two) = (spot(client, board), spot(client, shell));
        one.zip(two).is_some_and(|(one, two)| one.0 != two.0)
    });
    client.done(&Request::swap(board, shell));
    client.done(&Request::rename_block(board, Some("Plan".to_owned())));
    client.until("its name", |client| name(client, board) == Some("Plan"));
    here.draw(&mut client, " or not?");
    agree(&here, &mut client);

    let before = spot(&client, board);
    client.done(&Request::close(CloseTarget::Block(board), 60_000));
    let closes = |client: &Client| client.mirror.view().unwrap().closing(board).is_some();
    client.until("it closes", |client| closes(client));
    client.done(&Request::undo_close(None));
    client.until("it is back", |client| !closes(client));
    assert_eq!(spot(&client, board), before);

    // Another client finds all of it as it was left.
    let mut again = here.joined();
    assert_eq!(spot(&again, board), before);
    assert_eq!(name(&again, board), Some("Plan"));
    let view = here.look(&mut again, &[BITMAP]).unwrap();
    assert_eq!(&shown(&mut again, view).body[..], b"one or not?");
}

/// `phux snapshot` of a block without a screen gives what it shows, to a file. It is
/// no recording, which is of terminals.
#[test]
fn a_kind_nobody_heard_of_is_read_into_a_file() {
    let (here, _) = Here::new();
    let client = here.joined();
    let board = client.mirror.view().unwrap().block(here.board).unwrap();
    let at = format!("@{}", board.alias.0);
    let home = here.home.path();
    let says = |args: &[&str]| phux_at(home, &home.join("two").join(SOCKET), args);
    let told = says(&["snapshot", &at]);
    assert_eq!(told.code, Some(0), "{told:?}");
    assert!(told.out.starts_with("3 bytes of toy.bitmap/1"), "{told:?}");
    let about = says(&["snapshot", "--json", "--out", "board", &at]).json();
    assert_eq!(about["bytes"], 3, "{about}");
    assert_eq!(std::fs::read(home.join("board")).unwrap(), b"one");
    let film = says(&["rec", "--json", "-o", "a.cast", &at]);
    assert_eq!(film.refusal().0, "wrong_resource_kind");
    let tail = says(&["snapshot", "--json", "--tail", "5", &at]);
    assert_eq!(tail.refusal().0, "usage_error");
}
