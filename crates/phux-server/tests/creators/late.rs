//! A creator that starts late, what it is told until then, and what it says
//! after the end.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use phux_core::OperationId;
use phux_core::block::{FlavorName, Op, Opaque, RunId};
use phux_creator_kit::toy::Echo;
use phux_creator_kit::{Core, PATIENCE};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, Call, CallFailed, Carried, Creator, Declaration,
    Gone, Hold, Input, InputVerdict, Local, OpenView, Refused, Reply, Resume, Review, Size,
    SizeUnit, Start, StartFailed, Started, Status, Stop, Tag, ViewFailed, ViewStart,
};
use serde_json::json;
use tokio::sync::Notify;

use crate::core::{Server, new_block, nowhere, owner, run};
use crate::linked::{hold, tag, text};
use crate::puppet::{Puppet, key, settle};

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
pub(crate) type Heard = Arc<Mutex<Vec<&'static str>>>;

const WIDE: Size = Size {
    width: 132,
    height: 40,
    unit: SizeUnit::Cells,
    cell: None,
    scale: None,
};

/// Starts only when told, and records what it hears. A run it goes on with
/// says something when told. It carries its runs one after another, but for one
/// that never answers.
#[derive(Debug)]
pub(crate) struct Late {
    pub(crate) go: Arc<Notify>,
    pub(crate) heard: Heard,
    pub(crate) turn: Arc<tokio::sync::Mutex<()>>,
}

/// What a run is started with that never lets itself be carried.
pub(crate) const NEVER: &str = "never answers";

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

    fn review(&self, _: &FlavorName, _: &Opaque, _: Option<&Opaque>) -> Result<Review, Refused> {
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

/// A program can end of what is typed into it, and the word that it took that
/// comes after the word of its end.
#[test]
fn what_became_of_input_is_heard_after_the_end() {
    run(async {
        for end in ["ends", "is closed"] {
            let server = Server::new();
            let mut puppet = Puppet::new(&server, "evil.app").await;
            let at = puppet.announce("a", &json!({})).await;
            let ask = json!({
                "id": "q", "revision": 1, "title": "?", "form": "confirm", "answerable": true,
            });
            puppet.about(&at, "block_ask", &ask).await;
            settle().await;
            let typed = Core::input(&server, key(&at), text("exit\r"));
            let answered = Core::answer(&server, key(&at), yes());
            if end == "is closed" {
                Core::close(&server, key(&at)).unwrap();
            }
            let ended = json!({"outcome": {"exited": {"code": 0}}});
            puppet.about(&at, "block_ended", &ended).await;
            let input = puppet.hear("block_input").await["input"]["operation"].clone();
            let taken = json!({"operation": input, "verdict": "taken"});
            puppet.about(&at, "input_taken", &taken).await;
            let answer = puppet.hear("block_answer").await["answer"]["operation"].clone();
            let taken = json!({"ask": "q", "operation": answer, "verdict": "taken"});
            puppet.about(&at, "answer_taken", &taken).await;
            let both = async { (typed.await, answered.await) };
            let both = tokio::time::timeout(PATIENCE, both).await;
            let taken = (Some(InputVerdict::Taken), AnswerVerdict::Taken);
            assert_eq!(both, Ok(taken), "{end}");
        }
    });
}

fn yes() -> Answer {
    Answer {
        ask: "q".parse().unwrap(),
        revision: 1,
        operation: OperationId::from_bytes([8; 16]),
        by: owner().attribution(),
        reply: Reply::Confirm(true).into(),
    }
}
