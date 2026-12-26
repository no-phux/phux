//! A creator that starts late, and what it is told until then.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use phux_core::block::{FlavorName, Op, Opaque, RunId};
use phux_creator_kit::Core;
use phux_creator_kit::toy::Echo;
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, Call, CallFailed, Creator, Declaration, Gone, Input,
    InputVerdict, Local, OpenView, Refused, Resume, Review, Size, SizeUnit, Start, StartFailed,
    Started, Status, Stop, Tag, ViewFailed, ViewStart,
};
use tokio::sync::Notify;

use crate::core::{Server, new_block, nowhere, run};
use crate::linked::{hold, tag};
use crate::puppet::settle;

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
/// says something when told.
#[derive(Debug)]
pub(crate) struct Late {
    pub(crate) go: Arc<Notify>,
    pub(crate) heard: Heard,
}

#[derive(Debug)]
struct LateIo {
    heard: Heard,
}

impl Creator for Late {
    fn declare(&self) -> Declaration {
        Echo::default().declare()
    }

    fn registered(&self, core: phux_resource::creator::CreatorPort) {
        core.list_done();
    }

    fn start(&self, _: Start, _: BlockPort) -> Local<Result<Started, StartFailed>> {
        let go = self.go.clone();
        let heard = self.heard.clone();
        Box::pin(async move {
            go.notified().await;
            Ok(Started {
                io: Arc::new(LateIo { heard }),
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
        tokio::task::spawn_local(async move {
            go.notified().await;
            port.status(Status::default());
        });
        Box::pin(async {
            Ok(Started {
                io: Arc::new(LateIo { heard }),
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
