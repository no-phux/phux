//! The kit's own creators, described to the checks.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use phux_core::block::{Attribution, CreatorName, Evidence, NameError, Opaque, OutsideKind, Party};
use phux_resource::creator::{
    Body, Local, MethodTarget, Reply, Size, SizeUnit, TELL, TELL_FORMAT, Tell, WhenBusy,
};
use tokio::sync::mpsc;

use crate::link::{Link, link};
use crate::linked::Linked;
use crate::stand_in::{self, StandIn};
use crate::subject::{Form, InputSample, MethodSample, Opens, Samples, Subject};
use crate::toy::{Board, Echo};

fn named<T: std::str::FromStr<Err = NameError>>(text: &str) -> T {
    let name = text.parse();
    name.unwrap_or_else(|error| unreachable!("{text}: {error}"))
}

fn opaque(format: &str, bytes: impl Into<Vec<u8>>) -> Opaque {
    Opaque {
        format: format.into(),
        bytes: bytes.into().into(),
    }
}

fn sample(method: &str, on: MethodTarget, args: Opaque) -> MethodSample {
    MethodSample {
        method: named(method),
        on,
        args,
    }
}

/// The arguments that say `text` to a block.
#[must_use]
pub fn tell(text: &str) -> Opaque {
    let tell = Tell {
        text: text.to_owned(),
        when_busy: WhenBusy::Queue,
    };
    opaque(TELL_FORMAT, serde_json::to_vec(&tell).unwrap_or_default())
}

/// [`Echo`], which is linked and typed into.
#[derive(Debug)]
pub struct EchoSubject(Linked);

impl Default for EchoSubject {
    fn default() -> Self {
        Self(Linked::new(Arc::new(Echo::default())))
    }
}

impl Subject for EchoSubject {
    fn creator(&self) -> CreatorName {
        named("toy.echo")
    }

    fn form(&self) -> Form {
        Form::Linked
    }

    fn connect(&self) -> Link {
        self.0.connect()
    }

    fn hand_over(&self) -> Local<()> {
        let linked = self.0.clone();
        Box::pin(async move { linked.hand_over().await })
    }

    fn samples(&self) -> Samples {
        let pieces = ["a", "b", "\n", "c", "pasted words", "d", "e"];
        Samples {
            opens: Some(Opens {
                flavor: Echo::flavor(),
                good: Echo::options("hello "),
                bad: opaque("some.other/1", "hello"),
            }),
            comes_back: true,
            reads: vec![sample("text", MethodTarget::Block, opaque("none/1", ""))],
            input: Some(InputSample {
                format: named("text/plain"),
                pieces: pieces.iter().map(|text| Body::from(*text)).collect(),
                output: named("screen"),
                shows: pieces.concat().into_bytes(),
            }),
            size: Some(Size {
                width: 80,
                height: 24,
                unit: SizeUnit::Cells,
                cell: Some((8, 16)),
            }),
            ..Samples::default()
        }
    }
}

/// [`Board`], which is linked and has nothing to type into.
#[derive(Debug)]
pub struct BoardSubject(Linked);

impl Default for BoardSubject {
    fn default() -> Self {
        Self(Linked::new(Arc::new(Board::default())))
    }
}

impl Subject for BoardSubject {
    fn creator(&self) -> CreatorName {
        named("toy.board")
    }

    fn form(&self) -> Form {
        Form::Linked
    }

    fn connect(&self) -> Link {
        self.0.connect()
    }

    fn hand_over(&self) -> Local<()> {
        let linked = self.0.clone();
        Box::pin(async move { linked.hand_over().await })
    }

    fn samples(&self) -> Samples {
        let nothing = || opaque("none/1", "");
        Samples {
            opens: Some(Opens {
                flavor: Board::flavor(),
                good: Board::options("blank"),
                bad: opaque("some.other/1", "blank"),
            }),
            announces: true,
            comes_back: true,
            reads: vec![
                sample("look", MethodTarget::Block, nothing()),
                sample("count", MethodTarget::Creator, nothing()),
            ],
            calls: Some(sample("draw", MethodTarget::Block, Board::stroke("/"))),
            called_log: Some(named("events")),
            size: Some(Size {
                width: 640,
                height: 480,
                unit: SizeUnit::Pixels,
                cell: None,
            }),
            asks: Some((
                sample("draw", MethodTarget::Block, Board::stroke("?")),
                Reply::Confirm(true),
            )),
            ..Samples::default()
        }
    }
}

/// [`StandIn`], a program of its own, carried by a task here.
///
/// The service goes on when a connection is cut, as a real one would.
#[derive(Debug, Default)]
pub struct StandInSubject {
    service: Rc<RefCell<StandIn>>,
    send: RefCell<Option<mpsc::Sender<String>>>,
}

impl StandInSubject {
    /// Someone at Acme, as Acme itself says it.
    #[must_use]
    pub fn person(id: &str) -> Attribution {
        let creator: CreatorName = named(stand_in::NAME);
        Attribution {
            party: Party::Outside {
                creator: creator.clone(),
                id: named(id),
                kind: OutsideKind::Person.into(),
            }
            .into(),
            evidence: Evidence::Vouched { by: creator }.into(),
            label: None,
        }
    }
}

impl StandInSubject {
    /// Say a line of its own to phux, as another part of Acme would.
    pub fn say(&self, line: &str) -> bool {
        let send = self.send.borrow();
        let send = send.as_ref();
        send.is_some_and(|send| send.try_send(line.to_owned()).is_ok())
    }

    /// The line it registers with, without connecting.
    #[must_use]
    pub fn register(&self) -> String {
        let lines = self.service.borrow().clone().connect();
        lines.into_iter().next().unwrap_or_default()
    }
}

impl Subject for StandInSubject {
    fn creator(&self) -> CreatorName {
        named(stand_in::NAME)
    }

    fn form(&self) -> Form {
        Form::Outside
    }

    fn connect(&self) -> Link {
        let (ours, theirs) = link();
        let Link { send, mut recv } = ours;
        self.send.replace(Some(send.clone()));
        let service = self.service.clone();
        let first = service.borrow_mut().connect();
        tokio::task::spawn_local(async move {
            let mut lines = first;
            loop {
                for line in lines {
                    if send.send(line).await.is_err() {
                        return;
                    }
                }
                let Some(line) = recv.recv().await else {
                    return;
                };
                lines = service.borrow_mut().hear(&line);
            }
        });
        theirs
    }

    fn stir(&self) -> bool {
        let lines = self.service.borrow_mut().stir();
        // Every line, also after one that nobody took.
        let taken = lines.iter().filter(|line| self.say(line)).count();
        taken > 0
    }

    fn samples(&self) -> Samples {
        let nothing = || opaque("none/1", "");
        Samples {
            announces: true,
            comes_back: true,
            reads: vec![
                sample("members", MethodTarget::Block, nothing()),
                sample("conversations", MethodTarget::Creator, nothing()),
            ],
            calls: Some(sample(TELL, MethodTarget::Block, tell("Good evening."))),
            called_log: Some(named("events")),
            asks: Some((
                sample(TELL, MethodTarget::Block, tell("ask: Friday or Monday?")),
                Reply::Choice {
                    chosen: ["friday".to_owned()].into(),
                    custom: None,
                },
            )),
            stranger: Some(Self::person("mallory")),
            ..Samples::default()
        }
    }
}
