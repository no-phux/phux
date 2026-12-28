//! The creator `phux.mission`: the board of a mission as a block.
//!
//! It shows the mission of the session that the block is in, so moving it is
//! all there is to setting it up. It keeps nothing: the tasks are values of
//! that session, and it reads and writes them as `phux mission` does, as a
//! client of its own server, which does not count it as somebody who is there.
//!
//! It acts for whoever presses, as the owner. So what a method needs is what
//! the same change needs of a client, in the session and not only on the board:
//! `Organize`, and `Create` to start an agent.

mod acts;
mod switch;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use phux_client::blocks::{Link, LinkError, same};
use phux_core::OperationId;
use phux_core::block::{BlockKey, EndsWith, Facts, FlavorName, Opaque, Outcome, RunId};
use phux_protocol::kinds::Verb;
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, CONTRACT, Call, CallFailed, Carried, Creator,
    CreatorPort, Declaration, Delivery, Effect, Flavor, Gone, Input, InputVerdict, Local,
    MethodSpec, Need, NewSnapshot, OpenView, OutputSpec, Refused, Repeat, Resume, Review, Size,
    SizeUnit, Start, StartFailed, StartSummary, Started, Stop, Tag, ViewFailed, ViewStart,
};
use phux_resource::now_unix_ms;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::watch;

use self::switch::{Next, Switch};
use super::super::{Refusal, Server};
use super::document;
use super::person::owner;
use super::record::Mission;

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
/// Show the brief of a task under the table, or no longer.
pub(super) const BRIEF: &str = "brief";
/// Start the next task by itself, with `{"most": "2", "print": …}`; no more of
/// it; and a new task of the owner's, `{"task": "3", "print": …}`.
pub(super) const AUTO: &str = "auto";
pub(super) const AUTO_OFF: &str = "auto_off";
pub(super) const AUTO_ADD: &str = "auto_add";

/// The output that shows it.
const SHOWN: &str = "page";
/// All words in it are the creator's own or were made plain, so its buttons
/// work. Who doesn't know that takes the second.
const OWN: &str = "text/markdown;by=creator";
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

/// The creator of boards, for the server that listens at `socket`.
#[must_use]
pub(crate) fn mission_boards(socket: &Path) -> Arc<dyn Creator> {
    Arc::new(Boards {
        socket: socket.to_owned(),
        owner: owner(),
        rooms: Arc::default(),
    })
}

#[derive(Debug)]
struct Boards {
    socket: PathBuf,
    owner: String,
    /// Those that run, so that a start that is repeated finds its own.
    rooms: Rooms,
}

type Rooms = Arc<Mutex<BTreeMap<(BlockKey, RunId), Weak<Room>>>>;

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
    /// All boards of this server.
    rooms: Rooms,
    switch: Mutex<Switch>,
    /// The task whose brief is shown.
    brief: Mutex<Option<u32>>,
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

fn options(from: &Opaque) -> Result<Options, Refused> {
    if from.bytes.is_empty() {
        return Ok(Options::default());
    }
    serde_json::from_slice(&from.bytes).map_err(|why| Refused::new(why.to_string()))
}

fn method(name: &str, verbs: &[Verb], args: &[&str]) -> MethodSpec {
    let each = args.iter().map(|arg| (*arg, json!({"type": "string"})));
    let each: BTreeMap<_, _> = each.collect();
    let args = json!({"type": "object", "properties": each, "required": args});
    MethodSpec {
        name: named(name),
        effect: Effect::Write,
        need: Need::of(verbs),
        drives: false,
        // The argument is a mission task name, never a block selector.
        names: None,
        on_session: true,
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
            method(START, &[Verb::Create, Verb::Organize], &["task"]),
            method(TAKE, &[Verb::Organize], &["task"]),
            method(DONE, &[Verb::Organize], &["task"]),
            method(REOPEN, &[Verb::Organize], &["task"]),
            method(BRIEF, &[Verb::Organize], &["task"]),
            method(AUTO, &[Verb::Create, Verb::Organize], &["most", "print"]),
            method(
                AUTO_ADD,
                &[Verb::Create, Verb::Organize],
                &["task", "print"],
            ),
            method(AUTO_OFF, &[Verb::Organize], &[]),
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
    fn begin(
        &self,
        start: &Start,
        switch: Switch,
        port: BlockPort,
    ) -> Result<Started, StartFailed> {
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
            rooms: self.rooms.clone(),
            switch: Mutex::new(switch),
            brief: Mutex::default(),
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

/// The board contract is also available before a server starts.
pub(crate) fn mission_declaration() -> Declaration {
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

impl Creator for Boards {
    fn declare(&self) -> Declaration {
        mission_declaration()
    }

    /// Everything it has was started by core.
    fn registered(&self, core: CreatorPort) {
        core.list_done();
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        ready(self.begin(&start, Switch::default(), core))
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
        let switch = Switch::carried(&resume.carried.state);
        ready(self.begin(&resume.start, switch, core))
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
    let mut server = None;
    let mut last = String::new();
    loop {
        let now = *told.borrow_and_update();
        let Some(room) = room.upgrade().filter(|_| !now.over) else {
            return;
        };
        let drawn = room.draw(&mut server, &mut last).await;
        if let Ok(Some((mission, next))) = &drawn {
            room.start_next(mission, next.clone()).await;
            room.look_again();
        }
        drop(room);
        if let Err(why) = &drawn {
            tracing::debug!(why = why.err.message, "a board was not drawn");
            server = None;
        }
        let within = if now.watched || drawn.is_err() {
            LOOK_AGAIN
        } else {
            NOBODY_LOOKS
        };
        let again = async {
            let Some(Server { link, .. }) = &mut server else {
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

impl Room {
    async fn reach(&self) -> Result<Server, Refusal> {
        let link = Link::connect(&self.socket, CREATOR).await?;
        Ok(Server {
            link,
            json: true,
            socket: self.socket.clone(),
        })
    }

    /// The mission of the session that the board is in now.
    async fn mission(&self, server: &mut Server) -> Result<Option<Mission>, Refusal> {
        let me = same(&self.block).map_err(LinkError::from)?;
        let Some(at) = server.session_of_block(me).await? else {
            return Ok(None);
        };
        let host = server.link.host().await?;
        let mut sessions = host.sessions.iter().map(|line| &line.session);
        let name = sessions.find(|session| session.key == at);
        let name = name.map_or_default(|session| session.name.clone());
        server.mission_at(at, &name).await
    }

    /// Says which task is to be started now.
    async fn draw(
        &self,
        server: &mut Option<Server>,
        last: &mut String,
    ) -> Result<Option<(Mission, Next)>, Refusal> {
        let server = match server {
            Some(server) => server,
            None => server.insert(self.reach().await?),
        };
        let mut next = None;
        let page = if let Some(mission) = self.mission(server).await? {
            let board = server.board(mission).await?.of_this_session();
            let look = board.look();
            let (auto, task) = self.next(&look);
            next = task.map(|task| (board.mission().clone(), task));
            let agents = self.options.with.is_some();
            let switch = document::switch(auto.as_ref(), &look, agents);
            let brief = *lock(&self.brief);
            document::page(&board, agents, &switch, brief, now_unix_ms())
        } else {
            let _ = self.turn_off();
            document::none()
        };
        if page != *last {
            self.show(&page);
            *last = page;
        }
        Ok(next)
    }

    /// Show the brief of this task, or no longer.
    fn turn_page(&self, number: u32) {
        let mut open = lock(&self.brief);
        let is_open = *open == Some(number);
        *open = (!is_open).then_some(number);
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
        let methods = [START, TAKE, DONE, REOPEN, BRIEF, AUTO, AUTO_OFF, AUTO_ADD];
        if !methods.contains(&call.method.as_str()) {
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
        let _ = self.turn_off();
        self.sees.send_modify(|sees| sees.over = true);
        self.port.ended(Outcome::Finished { ok: true });
    }

    fn closed(&self, _: Gone) {
        let _ = self.turn_off();
        self.sees.send_modify(|sees| sees.over = true);
        self.port.ended(Outcome::Finished { ok: true });
    }

    fn view(&self, _: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        ready(Err(ViewFailed::NoFormat))
    }

    /// The next server process has the values too, so there is nothing to give
    /// it but its switch.
    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        let (state, hold) = self.hand_over();
        ready(Ok(Some(Carried {
            state,
            fds: Vec::new(),
            hold,
        })))
    }
}
