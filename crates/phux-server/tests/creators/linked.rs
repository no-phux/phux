//! Creators built into the server, through [`Linked`].

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_core::block::{BlockKey, CreatorName, FlavorName, OnEnd, Op, Opaque, RunId, RunState};
use phux_creator_kit::toy::{Board, Echo};
use phux_creator_kit::{Core, Restart};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, Body, Call, CallFailed, Carried, Creator,
    Declaration, Gone, Hold, Input, InputAct, InputVerdict, Local, OpenView, Refused, Resume,
    Review, Size, SizeUnit, Start, StartFailed, Started, Status, Stop, Tag, ViewFailed, ViewStart,
};
use phux_server::creators::{HandedOver, Linked, STREAM_CHUNKS};
use tokio::sync::Notify;

use crate::core::{Server, new_block, nowhere, run};
use crate::puppet::settle;

const SOON: Duration = Duration::from_secs(1);

fn tag(text: &str) -> Tag {
    text.parse().unwrap()
}

/// What the next server process gets, and this one gives up.
fn taken(handed: HandedOver) -> BTreeMap<(BlockKey, RunId), Resume> {
    assert!(handed.refused.is_empty());
    handed.holds.into_iter().for_each(Hold::taken);
    handed.carried
}

/// Link a creator in, as the server would.
fn hold(
    server: &Server,
    creator: Arc<dyn Creator>,
    carried: BTreeMap<(BlockKey, RunId), Resume>,
) -> Linked {
    let name = creator.declare().name;
    let (linked, said) = Linked::new(creator, carried, None);
    let id =
        server.with(|registry, _| registry.connect_built_in(&name, linked.clone(), said.clone()));
    let server = server.clone();
    tokio::task::spawn_local(async move {
        loop {
            said.more().await;
            server.with(|registry, now| registry.listen(id, now));
        }
    });
    linked
}

fn text(body: &'static str) -> Input {
    Input {
        format: tag("text/plain"),
        body: Body::from(body),
        act: InputAct::Typed,
        operation: Some(phux_core::OperationId::from_bytes([7; 16])),
        quiet_ms: None,
    }
}

#[test]
fn a_linked_creator_starts_is_typed_into_and_ends() {
    run(async {
        let server = Server::new();
        let echo = Arc::new(Echo::default());
        let name: CreatorName = echo.declare().name;
        drop(hold(&server, echo.clone(), BTreeMap::new()));
        settle().await;
        let opened = Core::open(&server, &name, &Echo::flavor(), Echo::options("hi "), None);
        let (block, run) = opened.await.unwrap();
        let verdict = Core::input(&server, block, text("a")).await;
        assert_eq!(verdict, Some(InputVerdict::Taken));
        settle().await;
        let (seq, bytes) = Core::stream(&server, block, &tag("screen"));
        assert!(seq > 0 && String::from_utf8_lossy(&bytes).contains('a'));
        let view = OpenView {
            output: tag("screen"),
            formats: echo.declare().flavors[0].outputs[0].formats.clone(),
            size: None,
            up: None,
        };
        let cut = Core::view(&server, block, view).await.unwrap();
        assert_eq!(cut.after, seq);
        assert!(Core::save(&server, block).await.is_ok());
        Core::stop(&server, block, Stop::Now);
        settle().await;
        assert!(Core::ended(&server, block, run).is_some());
        assert_eq!(echo.began(), 1);
    });
}

#[test]
fn a_linked_creator_announces_and_asks() {
    run(async {
        let server = Server::new();
        let board = Arc::new(Board::default());
        let name: CreatorName = board.declare().name;
        drop(hold(&server, board, BTreeMap::new()));
        settle().await;
        let model = Core::model(&server);
        let own: Vec<_> = model.blocks().filter(|b| b.external.is_some()).collect();
        assert_eq!(own.len(), 1, "its own block");
        assert_eq!(own[0].made_by.creator, name);
        // Closing it is answered: it goes on there.
        Core::close(&server, own[0].key).unwrap();
        settle().await;
        assert_eq!(Core::model(&server).stops().count(), 0);
    });
}

/// The next server process never came, twice, so the run goes on in this one.
#[test]
fn a_carried_run_that_nobody_takes_goes_on_here() {
    run(async {
        let server = Server::new();
        let echo = Arc::new(Echo::default());
        let name: CreatorName = echo.declare().name;
        let linked = hold(&server, echo, BTreeMap::new());
        settle().await;
        let opened = Core::open(&server, &name, &Echo::flavor(), Echo::options("hi "), None);
        let Ok((block, _)) = opened.await else {
            panic!("it did not open");
        };
        for typed in ["a", "b"] {
            let handed = linked.hand_over(SOON).await;
            assert_eq!(handed.carried.len(), 1);
            let again = linked.hand_over(SOON).await;
            assert_eq!(again.refused.len(), 1, "it is carried already");
            drop(handed);
            let verdict = Core::input(&server, block, text(typed)).await;
            assert_eq!(verdict, Some(InputVerdict::Taken));
        }
        settle().await;
        let (_, bytes) = Core::stream(&server, block, &tag("screen"));
        assert!(String::from_utf8_lossy(&bytes).ends_with("ab"));
    });
}

/// What an upgrade carried over goes on under the same run, and what could
/// not be carried is lost.
#[test]
fn a_carried_run_goes_on_in_the_next_server() {
    run(async {
        for is_carried in [true, false] {
            let server = Server::new();
            let echo = Arc::new(Echo::default());
            let name: CreatorName = echo.declare().name;
            let linked = hold(&server, echo, BTreeMap::new());
            settle().await;
            let options = Echo::options("hi ");
            let opened = Core::open(&server, &name, &Echo::flavor(), options, None);
            let (block, run) = opened.await.unwrap();
            Core::input(&server, block, text("a")).await;
            let mut carried = taken(linked.hand_over(SOON).await);
            assert_eq!(carried.len(), 1);
            if !is_carried {
                carried.clear();
            }
            Core::restart(&server, Restart::Upgrade).await.unwrap();
            drop(hold(&server, Arc::new(Echo::default()), carried));
            settle().await;
            let model = Core::model(&server);
            let now = model.block(block).unwrap().run.clone().unwrap();
            assert_eq!(now.id, run);
            if !is_carried {
                // Without a proof it is not of the same line, so nobody can
                // say yet that it is lost.
                assert_eq!(now.state, RunState::Running);
                assert_eq!(Core::input(&server, block, text("b")).await, None);
                continue;
            }
            let verdict = Core::input(&server, block, text("b")).await;
            assert_eq!(verdict, Some(InputVerdict::Taken));
            settle().await;
            let (_, bytes) = Core::stream(&server, block, &tag("screen"));
            assert!(String::from_utf8_lossy(&bytes).ends_with("ab"));
        }
    });
}

/// Far more than waits for a program from outside before that is given up. A
/// creator that is built in never is: every program would end with it.
#[test]
fn a_thousand_blocks_speak_and_end_at_once() {
    run(async {
        let server = Server::new();
        let echo = Arc::new(Echo::default());
        let name: CreatorName = echo.declare().name;
        drop(hold(&server, echo, BTreeMap::new()));
        settle().await;
        let mut blocks = Vec::new();
        for _ in 0..1000 {
            let options = Echo::options("");
            let opened = Core::open(&server, &name, &Echo::flavor(), options, None);
            blocks.push(opened.await.unwrap());
        }
        for (block, _) in &blocks {
            let sent = server.with(|registry, _| registry.input(*block, text("last words")));
            assert!(sent.is_ok());
            Core::stop(&server, *block, Stop::Now);
        }
        // The server writes only so often. This ends when all of them came.
        for (block, run) in blocks {
            while Core::ended(&server, block, run).is_none() {
                settle().await;
            }
        }
        assert!(server.see(|registry| registry.is_ready(&name)));
    });
}

/// Each says something before the server listens for the first time, as after
/// an upgrade.
#[test]
fn hundreds_of_carried_blocks_speak_at_once() {
    run(async {
        let server = Server::new();
        let echo = Arc::new(Echo::default());
        let name: CreatorName = echo.declare().name;
        let linked = hold(&server, echo, BTreeMap::new());
        settle().await;
        for _ in 0..300 {
            let options = Echo::options("");
            let opened = Core::open(&server, &name, &Echo::flavor(), options, None);
            opened.await.unwrap();
        }
        let carried = taken(linked.hand_over(SOON).await);
        Core::restart(&server, Restart::Upgrade).await.unwrap();
        let go = Arc::new(Notify::new());
        let late = Arc::new(Late {
            go: go.clone(),
            heard: Heard::default(),
            turn: Arc::default(),
        });
        drop(hold(&server, late, carried));
        settle().await;
        go.notify_waiters();
        settle().await;
        assert!(server.see(|registry| registry.is_ready(&name)));
    });
}

/// One noisy block starts over from a new picture. The others do not notice.
#[test]
fn a_noisy_stream_costs_nobody_else_anything() {
    run(async {
        let server = Server::new();
        let echo = Arc::new(Echo::default());
        let name: CreatorName = echo.declare().name;
        let linked = hold(&server, echo, BTreeMap::new());
        settle().await;
        let mut blocks = Vec::new();
        for _ in 0..2 {
            let options = Echo::options("");
            let opened = Core::open(&server, &name, &Echo::flavor(), options, None);
            blocks.push(opened.await.unwrap().0);
        }
        let screen = tag("screen");
        for burst in 0..3 {
            // All of it before the server takes any: nothing here waits.
            for _ in 0..3 * STREAM_CHUNKS {
                let input = Input {
                    operation: None,
                    ..text("x")
                };
                let sent = server.with(|registry, _| registry.input(blocks[0], input));
                assert!(sent.is_ok());
            }
            let quiet = Core::input(&server, blocks[1], text("y")).await;
            assert_eq!(quiet, Some(InputVerdict::Taken), "burst {burst}");
            settle().await;
            // Whole again, and every later change still fits.
            let (seq, bytes) = Core::stream(&server, blocks[0], &screen);
            let view = OpenView {
                output: screen.clone(),
                formats: vec![tag("text/plain")],
                size: None,
                up: None,
            };
            let cut = Core::view(&server, blocks[0], view).await.unwrap();
            assert_eq!((seq, bytes.as_slice()), (cut.after, &cut.body[..]));
            assert_eq!(bytes, vec![b'x'; (burst + 1) * 3 * STREAM_CHUNKS]);
        }
        let (_, bytes) = Core::stream(&server, blocks[1], &screen);
        assert_eq!(bytes, b"yyy");
        drop(linked);
    });
}

/// An upgrade carries more runs than fit in the queue at once.
#[test]
fn every_carried_run_comes_back_however_many_there_are() {
    run(async {
        let server = Server::new();
        let echo = Arc::new(Echo::default());
        let name: CreatorName = echo.declare().name;
        let linked = hold(&server, echo, BTreeMap::new());
        settle().await;
        let count = 500;
        for _ in 0..count {
            let options = Echo::options("");
            let opened = Core::open(&server, &name, &Echo::flavor(), options, None);
            opened.await.unwrap();
        }
        let carried = taken(linked.hand_over(SOON).await);
        assert_eq!(carried.len(), count);
        Core::restart(&server, Restart::Upgrade).await.unwrap();
        drop(hold(&server, Arc::new(Echo::default()), carried));
        tokio::time::sleep(Duration::from_secs(30)).await;
        let model = Core::model(&server);
        let newest = model
            .blocks()
            .filter_map(|b| Some(b.run.as_ref()?.generation));
        let newest = newest.max().unwrap();
        let back = model.blocks().filter(|block| {
            let run = block.run.as_ref().unwrap();
            run.state == RunState::Running && run.generation == newest
        });
        assert_eq!(back.count(), count);
    });
}

/// Together they take far longer than one may. Only the one that never answers
/// is refused, once the others are done.
#[test]
fn runs_that_are_carried_one_after_another_are_not_late() {
    run(async {
        let server = Server::new();
        let go = Arc::new(Notify::new());
        let late = Arc::new(Late {
            go: go.clone(),
            heard: Heard::default(),
            turn: Arc::default(),
        });
        let name = late.declare().name;
        let linked = hold(&server, late, BTreeMap::new());
        settle().await;
        let mut blocks = Vec::new();
        for greeting in ["", "", NEVER, "", "", ""] {
            go.notify_one();
            let options = Echo::options(greeting);
            let opened = Core::open(&server, &name, &Echo::flavor(), options, None);
            blocks.push(opened.await.unwrap());
        }
        let never = blocks.remove(2);
        // Enough for one of them, and not for three.
        let within = Duration::from_millis(140);
        let handed = linked.hand_over(within).await;
        assert!(handed.carried.into_keys().eq(blocks));
        let refused: Vec<_> = handed.refused.into_iter().collect();
        assert_eq!(
            refused,
            [(never, Refused::new("it did not answer in time"))]
        );
    });
}

/// A disk that fails for a moment stops what has to be stored and nothing
/// else: every terminal is in one built-in creator.
#[test]
fn what_needs_no_storing_goes_on_while_the_store_fails() {
    run(async {
        let server = Server::new();
        let echo = Arc::new(Echo::default());
        let name: CreatorName = echo.declare().name;
        let linked = hold(&server, echo, BTreeMap::new());
        settle().await;
        let mut blocks = Vec::new();
        for _ in 0..2 {
            let options = Echo::options("");
            let opened = Core::open(&server, &name, &Echo::flavor(), options, None);
            blocks.push(opened.await.unwrap());
        }
        let [(ends, run), (goes_on, _)] = [blocks[0], blocks[1]];
        // It says that this one ended, and that can't be stored.
        Core::stop(&server, ends, Stop::Now);
        server.works.set(Some(0));
        settle().await;
        assert!(server.see(phux_server::creators::Registry::is_stalled));
        let count = 500;
        for _ in 0..count {
            let verdict = Core::input(&server, goes_on, text("x")).await;
            assert_eq!(verdict, Some(InputVerdict::Taken));
        }
        let (_, bytes) = Core::stream(&server, goes_on, &tag("screen"));
        assert_eq!(bytes, vec![b'x'; count]);
        assert!(Core::ended(&server, ends, run).is_none());
        // Then it is stored, and nothing was lost.
        server.works.set(None);
        server.with(phux_server::creators::Registry::retry);
        assert!(Core::ended(&server, ends, run).is_some());
        assert!(!server.see(phux_server::creators::Registry::is_stalled));
        let verdict = Core::input(&server, goes_on, text("y")).await;
        assert_eq!(verdict, Some(InputVerdict::Taken));
        drop(linked);
    });
}

/// An ended run stays reachable, for its last picture, as long as its block.
#[test]
fn an_ended_run_is_let_go_with_its_block() {
    run(async {
        let server = Server::new();
        let echo = Arc::new(Echo::default());
        let name: CreatorName = echo.declare().name;
        let linked = hold(&server, echo, BTreeMap::new());
        settle().await;
        let options = Echo::options("hi ");
        let mut new = new_block(&name, &Echo::flavor(), &options);
        new.on_end = OnEnd::Keep;
        let op = Op::Open {
            block: Box::new(new),
            at: nowhere(),
            on: None,
        };
        let opened = server.ask_with(op, vec![options], None).unwrap();
        let block = opened.reply.blocks[0].block;
        settle().await;
        Core::stop(&server, block, Stop::Now);
        settle().await;
        let state = |server: &Server| {
            let model = Core::model(server);
            model
                .block(block)
                .map(|block| block.run.clone().unwrap().state)
        };
        assert_eq!(state(&server), Some(RunState::Ended));
        let held = || format!("{linked:?}").contains(&block.to_string());
        assert!(held());
        Core::close(&server, block).unwrap();
        settle().await;
        assert_eq!(state(&server), None);
        assert!(!held());
    });
}

/// A start that has not finished still has to hear its size, who looks at it,
/// and that the run is over.
/// Otherwise the program keeps going after phux has given it up.
#[test]
fn a_slow_start_still_hears_what_was_said_meanwhile() {
    run(async {
        for close in [false, true] {
            let server = Server::new();
            let go = Arc::new(Notify::new());
            let heard = Heard::default();
            let late = Arc::new(Late {
                go: go.clone(),
                heard: heard.clone(),
                turn: Arc::default(),
            });
            let name = late.declare().name.clone();
            drop(hold(&server, late, BTreeMap::new()));
            settle().await;
            let options = Echo::options("");
            let op = Op::Open {
                block: Box::new(new_block(&name, &Echo::flavor(), &options)),
                at: nowhere(),
                on: None,
            };
            let opened = server.ask_with(op, vec![options], None).unwrap();
            let block = opened.reply.blocks[0].block;
            // The start is waiting. A size and a stop or a close now must not be lost.
            tokio::task::yield_now().await;
            Core::resize(&server, block, WIDE);
            server.with(|registry, _| {
                registry.watched(block, RunId(1), &tag("screen"), true);
            });
            if close {
                Core::close(&server, block).unwrap();
            } else {
                Core::stop(&server, block, Stop::Now);
            }
            tokio::task::yield_now().await;
            go.notify_one();
            settle().await;
            let end = if close { "close" } else { "stop" };
            assert_eq!(*heard.lock().unwrap(), ["size", "watched", end]);
        }
    });
}

/// What a run was told, in order.
type Heard = Arc<Mutex<Vec<&'static str>>>;

const WIDE: Size = Size {
    width: 132,
    height: 40,
    unit: SizeUnit::Cells,
    cell: None,
};

/// Starts only when told, and records what it hears. A run it goes on with
/// says something when told. It carries its runs one after another, but for one
/// that never answers.
#[derive(Debug)]
struct Late {
    go: Arc<Notify>,
    heard: Heard,
    turn: Arc<tokio::sync::Mutex<()>>,
}

const NEVER: &str = "never answers";

#[derive(Debug)]
struct LateIo {
    heard: Heard,
    /// `None` when it never answers.
    turn: Option<Arc<tokio::sync::Mutex<()>>>,
}

impl Creator for Late {
    fn declare(&self) -> Declaration {
        Echo::default().declare()
    }

    fn registered(&self, core: phux_resource::creator::CreatorPort) {
        core.list_done();
    }

    fn start(&self, start: Start, _: BlockPort) -> Local<Result<Started, StartFailed>> {
        let go = self.go.clone();
        let heard = self.heard.clone();
        let answers = start.options != Echo::options(NEVER);
        let turn = answers.then(|| self.turn.clone());
        Box::pin(async move {
            go.notified().await;
            Ok(Started {
                io: Arc::new(LateIo { heard, turn }),
                fast: None,
                proc: None,
            })
        })
    }

    fn review(&self, _: &FlavorName, _: &Opaque) -> Result<Review, Refused> {
        Err(Refused::new("no"))
    }

    fn resume(&self, _: Resume, port: BlockPort) -> Local<Result<Started, StartFailed>> {
        let (go, heard) = (self.go.clone(), self.heard.clone());
        let turn = Some(self.turn.clone());
        tokio::task::spawn_local(async move {
            go.notified().await;
            port.status(Status::default());
        });
        Box::pin(async {
            Ok(Started {
                io: Arc::new(LateIo { heard, turn }),
                fast: None,
                proc: None,
            })
        })
    }

    fn call(&self, _: Call) -> Local<Result<Opaque, CallFailed>> {
        Box::pin(async { Err(Refused::new("no").into()) })
    }
}

impl BlockIo for LateIo {
    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        let turn = self.turn.clone();
        Box::pin(async move {
            let Some(turn) = turn else {
                return std::future::pending().await;
            };
            let _turn = turn.lock().await;
            settle().await;
            Ok(Some(Carried {
                state: Echo::options(""),
                fds: Vec::new(),
                hold: Hold::default(),
            }))
        })
    }

    fn watched(&self, output: &Tag, watched: bool) {
        assert_eq!((output.as_str(), watched), ("screen", true));
        self.heard.lock().unwrap().push("watched");
    }

    fn input(&self, _: Input) -> Option<InputVerdict> {
        Some(InputVerdict::NotTaken)
    }

    fn resize(&self, size: Size) -> Result<(), Refused> {
        assert_eq!(size, WIDE);
        self.heard.lock().unwrap().push("size");
        Ok(())
    }

    fn call(&self, _: Call) -> Local<Result<Opaque, CallFailed>> {
        Box::pin(async { Err(Refused::new("no").into()) })
    }

    fn answer(&self, _: Answer) -> Local<AnswerVerdict> {
        Box::pin(async { AnswerVerdict::TooLate })
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        Box::pin(async { Ok(None) })
    }

    fn stop(&self, _: Stop) {
        self.heard.lock().unwrap().push("stop");
    }

    fn closed(&self, _: Gone) {
        self.heard.lock().unwrap().push("close");
    }

    fn view(&self, _: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        Box::pin(async { Err(ViewFailed::NoFormat) })
    }
}
