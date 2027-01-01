//! The kit's own creators, described to the checks.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use phux_core::block::{
    Attribution, CreatorName, Evidence, ExternalId, NameError, Opaque, OutsideKind, Party,
};
use phux_resource::creator::{
    Body, Local, Reply, Size, SizeUnit, TELL, TELL_FORMAT, Tell, WhenBusy,
};
use tokio::sync::mpsc;

use crate::link::{Link, link};
use crate::linked::Linked;
use crate::stand_in::{self, StandIn, Timer};
use crate::subject::{Form, InputSample, MethodSample, On, Opens, Samples, Subject};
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

fn sample(method: &str, on: On, args: Opaque) -> MethodSample {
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
pub struct EchoSubject(Arc<Echo>, Linked);

impl Default for EchoSubject {
    fn default() -> Self {
        let echo = Arc::new(Echo::default());
        Self(echo.clone(), Linked::new(echo))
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
        self.1.connect()
    }

    fn hand_over(&self) -> Local<()> {
        let linked = self.1.clone();
        Box::pin(async move { linked.hand_over().await })
    }

    fn began(&self) -> Option<usize> {
        Some(self.0.began())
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
            reads: vec![sample("text", On::Block, opaque("none/1", ""))],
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
                scale: None,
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
                sample("look", On::Block, nothing()),
                sample("count", On::Creator, nothing()),
            ],
            calls: Some(sample("draw", On::Block, Board::stroke("/"))),
            called_log: Some(named("events")),
            size: Some(Size {
                width: 640,
                height: 480,
                unit: SizeUnit::Pixels,
                cell: None,
                scale: None,
            }),
            asks: Some((
                sample("draw", On::Block, Board::stroke("?")),
                Reply::Confirm(true),
            )),
            ..Samples::default()
        }
    }
}

/// A creator that is only lines in and lines out.
pub trait Program: Default + 'static {
    /// The name it is installed under.
    const NAME: &'static str;

    /// What it says first on a new connection.
    fn connect(&mut self) -> Vec<String>;

    /// What it says to a line.
    fn hear(&mut self, line: &str) -> Vec<String>;

    /// What it says when something happens on its own side.
    fn stir(&mut self) -> Vec<String>;

    /// See [`Subject::go_private`]; also what it says about it.
    fn go_private(&mut self) -> Option<(String, String, Vec<String>)> {
        None
    }

    /// See [`Subject::began`].
    fn began(&self) -> Option<usize> {
        None
    }

    /// See [`Subject::redials`].
    fn redials(&self) -> bool;

    /// See [`Subject::samples`].
    fn samples() -> Samples;
}

/// A [`Program`], carried by a task here. It goes on when a connection is
/// cut, as a real one would.
#[derive(Debug, Default)]
pub struct Outside<P> {
    program: Rc<RefCell<P>>,
    send: RefCell<Option<mpsc::Sender<String>>>,
    connections: Rc<Cell<u64>>,
}

/// The chat service.
pub type StandInSubject = Outside<StandIn>;

/// The runner of small jobs.
pub type TimerSubject = Outside<Timer>;

impl<P: Program> Outside<P> {
    /// Say a line of its own to phux, as another part of it would.
    pub fn say(&self, line: &str) -> bool {
        let send = self.send.borrow();
        let send = send.as_ref();
        send.is_some_and(|send| send.try_send(line.to_owned()).is_ok())
    }

    /// Look at the program, or do something to it.
    pub fn with<R>(&self, f: impl FnOnce(&mut P) -> R) -> R {
        f(&mut self.program.borrow_mut())
    }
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

impl<P: Program> Subject for Outside<P> {
    fn creator(&self) -> CreatorName {
        named(P::NAME)
    }

    fn form(&self) -> Form {
        Form::Outside
    }

    fn connect(&self) -> Link {
        let (ours, theirs) = link();
        let Link { send, mut recv } = ours;
        self.send.replace(Some(send.clone()));
        let program = self.program.clone();
        let first = program.borrow_mut().connect();
        let number = self.connections.get() + 1;
        self.connections.set(number);
        let newest = self.connections.clone();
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
                // It hung up on this one when it made the next.
                if newest.get() != number {
                    return;
                }
                lines = program.borrow_mut().hear(&line);
            }
        });
        theirs
    }

    fn stir(&self) -> bool {
        let lines = self.program.borrow_mut().stir();
        // Every line, also after one that nobody took.
        let taken = lines.iter().filter(|line| self.say(line)).count();
        taken > 0
    }

    fn began(&self) -> Option<usize> {
        self.program.borrow().began()
    }

    fn redials(&self) -> Option<bool> {
        Some(self.program.borrow().redials())
    }

    fn go_private(&self) -> Option<(ExternalId, String)> {
        let (id, name, lines) = self.program.borrow_mut().go_private()?;
        for line in &lines {
            self.say(line);
        }
        Some((named(&id), name))
    }

    fn samples(&self) -> Samples {
        P::samples()
    }
}

impl Program for StandIn {
    const NAME: &'static str = stand_in::NAME;

    fn connect(&mut self) -> Vec<String> {
        Self::connect(self)
    }

    fn hear(&mut self, line: &str) -> Vec<String> {
        Self::hear(self, line)
    }

    fn stir(&mut self) -> Vec<String> {
        Self::stir(self)
    }

    fn go_private(&mut self) -> Option<(String, String, Vec<String>)> {
        Self::go_private(self)
    }

    fn redials(&self) -> bool {
        Self::redials(self)
    }

    fn samples() -> Samples {
        let nothing = || opaque("none/1", "");
        Samples {
            announces: true,
            comes_back: true,
            reads: vec![
                sample("members", On::Block, nothing()),
                sample("conversations", On::Creator, nothing()),
            ],
            calls: Some(sample(TELL, On::Block, tell("Good evening."))),
            called_log: Some(named("events")),
            asks: Some((
                sample(TELL, On::Block, tell("ask: Friday or Monday?")),
                Reply::Choice {
                    chosen: ["friday".to_owned()].into(),
                    custom: None,
                },
            )),
            stranger: Some(StandInSubject::person("mallory")),
            ..Samples::default()
        }
    }
}

impl Program for Timer {
    const NAME: &'static str = stand_in::TIMER;

    fn connect(&mut self) -> Vec<String> {
        Self::connect(self)
    }

    fn hear(&mut self, line: &str) -> Vec<String> {
        Self::hear(self, line)
    }

    fn stir(&mut self) -> Vec<String> {
        Self::stir(self)
    }

    fn began(&self) -> Option<usize> {
        Some(Self::began(self))
    }

    fn redials(&self) -> bool {
        Self::redials(self)
    }

    fn samples() -> Samples {
        let nothing = || opaque("none/1", "");
        Samples {
            opens: Some(Opens {
                flavor: named("countdown"),
                good: opaque("acme.timer/1", "tea"),
                bad: opaque("some.other/1", "tea"),
            }),
            comes_back: true,
            reads: vec![
                sample("laps", On::Block, nothing()),
                sample("running", On::Creator, nothing()),
            ],
            calls: Some(sample("lap", On::Block, nothing())),
            called_log: Some(named("log")),
            ..Samples::default()
        }
    }
}
