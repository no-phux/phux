//! The creator `phux.mission`: the board of a mission as a block.
//!
//! It shows the mission of the session that the block is in, so moving it is
//! all there is to setting it up. It keeps nothing: the tasks are values of
//! that session, and it reads and writes them as `phux mission` does, as a
//! client of its own server, which does not count it as somebody who is there.
//!
//! It acts for whoever presses, as the owner. So what a method needs is what
//! the same change needs of a client: `Organize`, and `Create` to start an
//! agent.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use phux_client::blocks::{Link, LinkError, same};
use phux_core::block::{
    Attribution, BlockKey, EndsWith, Facts, FlavorName, Opaque, Open, Outcome, Party, RunId,
};
use phux_core::{OperationId, PrincipalId};
use phux_protocol::kinds::Verb;
use phux_protocol::v2 as wire;
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, CONTRACT, Call, CallFailed, Carried, Creator,
    CreatorPort, Declaration, Delivery, Effect, Flavor, Gone, Hold, Input, InputVerdict, Local,
    MethodSpec, Need, NewSnapshot, OpenView, OutputSpec, Refused, Repeat, Resume, Review, Size,
    SizeUnit, Start, StartFailed, StartSummary, Started, Stop, Tag, ViewFailed, ViewStart,
};
use phux_resource::now_unix_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::super::{Refusal, Two};
use super::document;
use super::record::{Finished, Mission, Person, Task};
use super::steps::is_to_do;

pub(super) const CREATOR: &str = "phux.mission";
/// Its flavor.
pub(super) const BOARD: &str = "board";
/// How its options, arguments and answers are written.
pub(super) const FORMAT: &str = "application/json";
/// The methods. Each takes `{"task": "3"}`.
pub(super) const START: &str = "start";
pub(super) const TAKE: &str = "take";
pub(super) const DONE: &str = "done";
pub(super) const REOPEN: &str = "reopen";

/// The output that shows it.
const SHOWN: &str = "page";
/// All words in it are the creator's own or were made plain, so its buttons
/// work. Who doesn't know that takes the second.
const OWN: &str = "text/markdown;by=creator";
/// A person whose device has no name.
pub(super) const A_DEVICE: &str = "a paired device";
const MARKDOWN: &str = "text/markdown";
/// Times on the board, and blocks of other sessions, are looked at again while
/// somebody looks, and while nobody does.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
const NOBODY_LOOKS: Duration = Duration::from_secs(30);
/// Many changes at once are one new board.
const SETTLE: Duration = Duration::from_millis(100);
/// Calls whose answer is remembered, for whoever asks again.
const ANSWERS: usize = 64;

type Result<T = Opaque, E = CallFailed> = std::result::Result<T, E>;

/// How a board is opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Options {
    /// The integration that the Start button launches. Without it there is no
    /// such button.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) with: Option<String>,
    /// The folder that those agents work in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) folder: Option<PathBuf>,
}

/// What the person is called whose server this is.
pub(super) fn owner() -> String {
    let owner = std::env::var("USER").unwrap_or_default();
    if owner.is_empty() {
        return "owner".to_owned();
    }
    phux_chat::plain(&owner)
}

/// The creator of boards, for the server that listens at `socket`.
#[must_use]
pub fn mission_boards(socket: &Path) -> Arc<dyn Creator> {
    Arc::new(Boards {
        socket: socket.to_owned(),
        owner: owner(),
        rooms: Mutex::default(),
    })
}

#[derive(Debug)]
struct Boards {
    socket: PathBuf,
    owner: String,
    /// Those that run, so that a start that is repeated finds its own.
    rooms: Mutex<BTreeMap<(BlockKey, RunId), Weak<Room>>>,
}

/// What a board has to know to be drawn.
#[derive(Debug, Clone, Copy, Default)]
struct Sees {
    /// Somebody looks at it.
    watched: bool,
    over: bool,
}

/// A board that runs.
#[derive(Debug)]
struct Room {
    me: Weak<Self>,
    block: BlockKey,
    socket: PathBuf,
    owner: String,
    options: Options,
    port: BlockPort,
    sees: watch::Sender<Sees>,
    answers: Mutex<VecDeque<(OperationId, Result<(), CallFailed>)>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ready<T: 'static>(value: T) -> Local<T> {
    Box::pin(std::future::ready(value))
}

/// A name of this module's own.
fn named<T: FromStr>(text: &str) -> T {
    let name = text.parse();
    name.unwrap_or_else(|_| unreachable!("{text} is a good name"))
}

/// In the words of a command that was refused.
fn refused(why: &Refusal) -> CallFailed {
    let why = why.err.message.clone();
    CallFailed::Refused { why }
}

fn options(from: &Opaque) -> Result<Options, Refused> {
    if from.bytes.is_empty() {
        return Ok(Options::default());
    }
    serde_json::from_slice(&from.bytes).map_err(|why| Refused::new(why.to_string()))
}

/// Which task is meant. A button says every value as a text.
fn task(call: &Call) -> Result<u32, Refused> {
    let args: Value = serde_json::from_slice(&call.args.bytes).unwrap_or_default();
    let task = &args["task"];
    let number = task.as_u64().and_then(|number| u32::try_from(number).ok());
    let number = number.or_else(|| task.as_str()?.parse().ok());
    number.ok_or_else(|| Refused::new("say which task: {\"task\": \"3\"}"))
}

fn method(name: &str, verbs: &[Verb]) -> MethodSpec {
    let args = json!({
        "type": "object", "properties": {"task": {"type": "string"}}, "required": ["task"],
    });
    MethodSpec {
        name: named(name),
        effect: Effect::Write,
        need: Need::of(verbs),
        drives: false,
        args_schema: Some(args.to_string()),
        result_schema: None,
        repeat: Repeat::Once,
        timeout_ms: 30_000,
    }
}

fn flavor() -> Flavor {
    Flavor {
        name: named(BOARD),
        other_names: Vec::new(),
        title: "Mission board".to_owned(),
        opens: true,
        // It shows and changes what is kept at the session.
        open_need: Need::of(&[Verb::Create, Verb::Observe, Verb::Organize]),
        options_schema: None,
        options_format: named(FORMAT),
        outputs: vec![OutputSpec {
            name: named(SHOWN),
            delivery: Delivery::Snapshot,
            formats: vec![named(OWN), named(MARKDOWN)],
            watch: Need::of(&[Verb::Observe]),
        }],
        input: Vec::new(),
        input_need: Need::of(&[Verb::Input]),
        methods: vec![
            method(START, &[Verb::Create, Verb::Organize]),
            method(TAKE, &[Verb::Organize]),
            method(DONE, &[Verb::Organize]),
            method(REOPEN, &[Verb::Organize]),
        ],
        events: Vec::new(),
        size: SizeUnit::None,
        uses_ssh_keys: false,
        knows_reader: false,
        facts: Facts {
            placeable: true,
            needs_binding: false,
            can_be_bound_to: false,
            can_run_again: true,
            controllable: false,
            ends_with: EndsWith::Server,
            holds_server: false,
            converses: false,
        },
    }
}

impl Boards {
    fn begin(&self, start: &Start, port: BlockPort) -> Result<Started, StartFailed> {
        let options = options(&start.options).map_err(|why| StartFailed {
            stage: "options".to_owned(),
            errno: None,
            why: why.why,
        })?;
        let key = (start.block.block, start.run);
        let mut rooms = lock(&self.rooms);
        rooms.retain(|_, room| room.strong_count() > 0);
        if let Some(room) = rooms.get(&key).and_then(Weak::upgrade) {
            return Ok(started(room));
        }
        let (sees, told) = watch::channel(Sees::default());
        let room = Arc::new_cyclic(|me| Room {
            me: me.clone(),
            block: start.block.block,
            socket: self.socket.clone(),
            owner: self.owner.clone(),
            options,
            port,
            sees,
            answers: Mutex::default(),
        });
        rooms.insert(key, Arc::downgrade(&room));
        drop(rooms);
        tokio::task::spawn_local(follow(Arc::downgrade(&room), told));
        Ok(started(room))
    }
}

const fn started(io: Arc<Room>) -> Started {
    Started {
        io,
        fast: None,
        proc: None,
    }
}

impl Creator for Boards {
    fn declare(&self) -> Declaration {
        Declaration {
            name: named(CREATOR),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            contract: CONTRACT,
            requires: BTreeSet::new(),
            takes_flavors: false,
            flavors: vec![flavor()],
            methods: Vec::new(),
        }
    }

    /// Everything it has was started by core.
    fn registered(&self, core: CreatorPort) {
        core.list_done();
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        ready(self.begin(&start, core))
    }

    fn review(
        &self,
        _: &FlavorName,
        saved: &Opaque,
        _: Option<&Opaque>,
    ) -> Result<Review, Refused> {
        options(saved)?;
        Ok(Review {
            options: saved.clone(),
            summary: StartSummary::default(),
            needs_owner: false,
        })
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        // It may be this process that had it.
        lock(&self.rooms).remove(&(resume.start.block.block, resume.start.run));
        ready(self.begin(&resume.start, core))
    }

    fn call(&self, call: Call) -> Local<Result> {
        ready(Err(no_such_method(&call)))
    }
}

fn no_such_method(call: &Call) -> CallFailed {
    Refused::new(format!("no method {}", call.method)).into()
}

/// Draw it whenever it is another. Whoever reads it once gets what was drawn
/// last, so that has to be right when nobody looks too.
async fn follow(room: Weak<Room>, mut told: watch::Receiver<Sees>) {
    let mut two = None;
    let mut last = String::new();
    loop {
        let now = *told.borrow_and_update();
        let Some(room) = room.upgrade().filter(|_| !now.over) else {
            return;
        };
        let drawn = room.draw(&mut two, &mut last).await;
        drop(room);
        if let Err(why) = &drawn {
            tracing::debug!(why = why.err.message, "a board was not drawn");
            two = None;
        }
        let within = if now.watched || drawn.is_err() {
            LOOK_AGAIN
        } else {
            NOBODY_LOOKS
        };
        let again = async {
            let Some(Two { link, .. }) = &mut two else {
                return tokio::time::sleep(within).await;
            };
            // What is lost is found out when it is read again.
            let _ = tokio::time::timeout(within, link.next()).await;
            tokio::time::sleep(SETTLE).await;
        };
        tokio::select! {
            changed = told.changed() => if changed.is_err() { return },
            () = again => {}
        }
    }
}

/// Who pressed.
enum Who {
    /// A program, in this block that is called so.
    Block(wire::BlockRef, String),
    Person(Person),
}

impl Room {
    async fn reach(&self) -> Result<Two, Refusal> {
        let link = Link::connect(&self.socket, CREATOR).await?;
        Ok(Two {
            link,
            json: true,
            socket: self.socket.clone(),
        })
    }

    /// The mission of the session that the board is in now.
    async fn mission(&self, two: &mut Two) -> Result<Option<Mission>, Refusal> {
        let me = same(&self.block).map_err(LinkError::from)?;
        let Some(at) = two.session_of_block(me).await? else {
            return Ok(None);
        };
        let host = two.link.host().await?;
        let mut sessions = host.sessions.iter().map(|line| &line.session);
        let name = sessions.find(|session| session.key == at);
        let name = name.map_or_default(|session| session.name.clone());
        two.mission_at(at, &name).await
    }

    async fn draw(&self, two: &mut Option<Two>, last: &mut String) -> Result<(), Refusal> {
        let two = match two {
            Some(two) => two,
            None => two.insert(self.reach().await?),
        };
        let page = match self.mission(two).await? {
            Some(mission) => {
                let board = two.board(mission).await?.of_this_session();
                document::page(&board, self.options.with.is_some(), now_unix_ms())
            }
            None => document::none(),
        };
        if page != *last {
            self.show(&page);
            *last = page;
        }
        Ok(())
    }

    fn show(&self, page: &str) {
        let Ok(shown) = self.port.snapshot(SHOWN) else {
            return;
        };
        shown.set(NewSnapshot {
            format: named(OWN),
            size: None,
            body: page.as_bytes().to_vec().into(),
        });
    }

    async fn who(&self, two: &mut Two, from: &Attribution) -> Result<Who, Refusal> {
        if let Some(Party::Block(block)) = from.party.known() {
            let block: wire::BlockKey = same(&block.block).map_err(LinkError::from)?;
            let target = super::super::aim::read(&format!("^{block}"))?;
            // One on another computer is not known here.
            let found = two.link.resolve(&target).await.unwrap_or_default();
            if let Some(found) = found.into_iter().next() {
                return Ok(Who::Block(found.block, format!("@{}", found.alias.0)));
            }
        }
        let label = from.label.as_deref().map(phux_chat::plain);
        let label = label.map(|label| label.replace('\n', " "));
        let principal = match from.party.known() {
            Some(Party::Principal(principal)) => principal.clone(),
            _ => Open::Known(PrincipalId::Owner),
        };
        let name = match (&principal, label) {
            (_, Some(label)) => label,
            (Open::Known(PrincipalId::Owner), None) => self.owner.clone(),
            _ => A_DEVICE.to_owned(),
        };
        Ok(Who::Person(Person { name, principal }))
    }

    async fn act(&self, call: &Call) -> Result<(), CallFailed> {
        let number = task(call)?;
        let mut two = self.reach().await.map_err(|why| refused(&why))?;
        let mission = self.mission(&mut two).await.map_err(|why| refused(&why))?;
        let mission = mission.ok_or_else(|| Refused::new("this session has no mission"))?;
        if call.method.as_str() == START {
            return self.start(&mission, number).await;
        }
        let who = self.who(&mut two, &call.from).await;
        let who = who.map_err(|why| refused(&why))?;
        let (name, principal) = match &who {
            Who::Block(_, at) => (at.clone(), None),
            Who::Person(person) => (person.name.clone(), Some(person.principal.clone())),
        };
        let change = |task: &mut Task| match call.method.as_str() {
            TAKE => {
                is_to_do(number, task)?;
                match &who {
                    Who::Block(block, _) => task.is_done_by(Some(*block)),
                    Who::Person(person) => task.is_taken_by(person.clone()),
                }
                Ok(())
            }
            DONE => {
                let done = Finished {
                    at: now_unix_ms(),
                    note: None,
                    by: Some(name.clone()),
                    principal: principal.clone(),
                    proof: None,
                };
                task.finish(number, done)
            }
            _ => {
                task.reopen(Some(name.clone()));
                Ok(())
            }
        };
        let changed = two.change_task(mission.at, number, change).await;
        changed.map(drop).map_err(|why| refused(&why))
    }

    /// As it is typed. That is a program of its own, for it reads settings and
    /// looks for programs, and nothing may wait in the server for that.
    async fn start(&self, mission: &Mission, number: u32) -> Result<(), CallFailed> {
        let failed = |why: String| CallFailed::Failed { why };
        let Some(with) = &self.options.with else {
            let why = "this board was opened without an integration to start";
            return Err(Refused::new(why).into());
        };
        let program = phux_config::instance::running_executable();
        let mut run = tokio::process::Command::new(program.map_err(|why| failed(why.to_string()))?);
        run.env("PHUX_SOCKET", &self.socket)
            .args(["mission", START, &number.to_string(), "--json"])
            .arg(format!("--session={}", mission.session));
        if let Some(folder) = &self.options.folder {
            run.arg("--cwd").arg(folder);
        }
        run.arg(with).stdin(Stdio::null());
        let ran = run.output().await.map_err(|why| failed(why.to_string()))?;
        if ran.status.success() {
            return Ok(());
        }
        let said: Value = serde_json::from_slice(&ran.stdout).unwrap_or_default();
        let why = said["error"]["message"].as_str();
        Err(failed(why.unwrap_or("the agent did not start").to_owned()))
    }

    /// Draw it now: whoever pressed sees what came of it.
    fn look_again(&self) {
        self.sees.send_modify(|_| ());
    }

    /// The answer to a call that was made before.
    fn answered(&self, operation: Option<OperationId>) -> Option<Result<(), CallFailed>> {
        lock(&self.answers)
            .iter()
            .find(|(one, _)| Some(*one) == operation)
            .map(|(_, answer)| answer.clone())
    }

    fn remember(&self, operation: Option<OperationId>, answer: &Result<(), CallFailed>) {
        let Some(operation) = operation else { return };
        let mut answers = lock(&self.answers);
        if answers.len() == ANSWERS {
            answers.pop_front();
        }
        answers.push_back((operation, answer.clone()));
    }
}

impl BlockIo for Room {
    fn input(&self, _: Input) -> Option<InputVerdict> {
        Some(InputVerdict::NotTaken)
    }

    fn resize(&self, _: Size) -> Result<(), Refused> {
        Err(Refused::new("it has no size"))
    }

    fn watched(&self, _: &Tag, watched: bool) {
        self.sees.send_modify(|sees| sees.watched = watched);
    }

    fn call(&self, call: Call) -> Local<Result> {
        if ![START, TAKE, DONE, REOPEN].contains(&call.method.as_str()) {
            return ready(Err(no_such_method(&call)));
        }
        let me = self.me.clone();
        Box::pin(async move {
            let me = me.upgrade().ok_or_else(|| Refused::new("it is gone"))?;
            let answer = if let Some(answer) = me.answered(call.operation) {
                answer
            } else {
                let answer = me.act(&call).await;
                me.remember(call.operation, &answer);
                me.look_again();
                answer
            };
            answer.map(|()| Opaque {
                format: FORMAT.into(),
                bytes: b"{}".as_slice().into(),
            })
        })
    }

    fn answer(&self, _: Answer) -> Local<AnswerVerdict> {
        ready(AnswerVerdict::TooLate)
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        ready(Ok(None))
    }

    fn stop(&self, _: Stop) {
        self.sees.send_modify(|sees| sees.over = true);
        self.port.ended(Outcome::Finished { ok: true });
    }

    fn closed(&self, _: Gone) {
        self.sees.send_modify(|sees| sees.over = true);
        self.port.ended(Outcome::Finished { ok: true });
    }

    fn view(&self, _: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        ready(Err(ViewFailed::NoFormat))
    }

    /// The next server process has the values too, so there is nothing to give
    /// it but that this runs.
    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        ready(Ok(Some(Carried {
            state: Opaque {
                format: FORMAT.into(),
                bytes: b"{}".as_slice().into(),
            },
            fds: Vec::new(),
            hold: Hold::default(),
        })))
    }
}
