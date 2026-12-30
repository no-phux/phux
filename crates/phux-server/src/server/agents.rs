//! The creator `phux.agent`: the session of an agent, for each block.
//!
//! What runs an agent adds records to it, and anyone who may look reads them.
//! The records, their check and how many are kept are those of a 1.x agent
//! session. It has no process: it is there until its block goes, which is
//! bound to the block that the agent runs in.
//!
//! Where the agent has a server of its own, one can talk with it as well.

mod host;
mod log;
mod reach;
mod readers;
mod talk;
mod talking;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use bytes::Bytes;
use phux_agent_session::session::RecordRing;
use phux_core::block::{
    BlockKey, CreatorName, EndsWith, Facts, FlavorName, Opaque, Outcome, RunId,
};
use phux_protocol::kinds::Verb;
use phux_protocol::v2::agent::{
    ADD, ADDED, About, CREATOR, OPTIONS, PAGE, READ, READ_ARGS, RECORDED, RECORDS, SESSION,
};
use phux_protocol::v2::talk::{CONVERSATION, PANE, STOP, TALK, TELL};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockArg, BlockIo, BlockPort, CONTRACT, Call, CallFailed, Carried,
    Creator, CreatorPort, Declaration, Delivery, Effect, EventSpec, Flavor, Gone, Hold, Input,
    InputVerdict, Local, MethodSpec, Need, OpenView, OutputSpec, Refused, Repeat, Resume, Review,
    Size, SizeUnit, Start, StartFailed, Started, Stop, Tag, ViewFailed, ViewStart,
};
use serde::Serialize;
use tokio::sync::watch;

use self::host::Hears;
pub(super) use self::host::Told;
use self::log::{Log, Total};
pub(super) use self::reach::Here;
use self::reach::Reach;
pub(crate) use self::readers::Talker;
pub(super) use self::readers::Talkers;
use self::talking::Talking;
use super::settings::Current;
use super::terminal::named;

/// Most sessions at a time. One whose agent said that it is over makes room.
const MOST_SESSIONS: usize = 256;

type Result<T = Opaque, E = CallFailed> = std::result::Result<T, E>;

/// See the [module](self).
#[derive(Debug)]
pub(super) struct Agents<R: Reach = Here> {
    settings: Current,
    reach: Arc<R>,
    /// Those that are not over, so that a start that is repeated finds its own.
    sessions: Mutex<Sessions<R>>,
    /// The newest one in each block that has any, as the server says.
    newest: Mutex<BTreeMap<BlockKey, BlockKey>>,
    total: Total,
}

type Sessions<R> = BTreeMap<(BlockKey, RunId), Weak<Session<R>>>;

/// One session.
#[derive(Debug)]
struct Session<R: Reach> {
    me: Weak<Self>,
    port: BlockPort,
    log: Mutex<Log>,
    /// It is on its way to the next server process.
    is_carried: watch::Sender<bool>,
    reach: Arc<R>,
    talking: Mutex<Talking<R::Service>>,
    /// Held while the agent is looked for.
    looks: tokio::sync::Mutex<()>,
    /// Held while the agent is stopped.
    stops: tokio::sync::Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ready<T: 'static>(value: T) -> Local<T> {
    Box::pin(std::future::ready(value))
}

fn json(format: &str, value: &impl Serialize) -> Result {
    let bytes = serde_json::to_vec(value).map_err(|why| Refused::new(why.to_string()))?;
    Ok(opaque(format, bytes))
}

fn opaque(format: &str, bytes: Vec<u8>) -> Opaque {
    Opaque {
        format: format.into(),
        bytes: bytes.into(),
    }
}

fn args<'a>(call: &'a Call, format: &str) -> Result<&'a Bytes, Refused> {
    if *call.args.format == *format {
        return Ok(&call.args.bytes);
    }
    Err(Refused::new(format!("its arguments are {format}")))
}

fn failed(why: impl std::fmt::Display) -> StartFailed {
    StartFailed {
        stage: "options".to_owned(),
        errno: None,
        why: why.to_string(),
    }
}

fn method(name: &str, effect: Effect, verb: Verb, repeat: Repeat) -> MethodSpec {
    MethodSpec {
        name: named(name),
        effect,
        need: Need::of(&[verb]),
        drives: false,
        names: None,
        on_session: false,
        args_schema: None,
        result_schema: None,
        repeat,
        timeout_ms: 10_000,
    }
}

/// What is typed for an agent and does not go through its pane. It takes what
/// typing there takes.
fn typed(name: &str, repeat: Repeat) -> MethodSpec {
    MethodSpec {
        drives: true,
        names: Some(BlockArg {
            arg: named(PANE),
            need: Need::of(&[Verb::Input]),
            ties: false,
        }),
        ..method(name, Effect::Write, Verb::Input, repeat)
    }
}

fn flavor() -> Flavor {
    Flavor {
        name: named(SESSION),
        other_names: Vec::new(),
        title: "Agent session".to_owned(),
        opens: true,
        open_need: Need::of(&[Verb::Create]),
        options_schema: None,
        options_format: named(OPTIONS),
        outputs: vec![OutputSpec {
            name: named(CONVERSATION),
            delivery: Delivery::Stream,
            formats: vec![named(TALK)],
            // It has what the pane never showed, so to look on is not enough.
            watch: Need::of(&[Verb::Observe, Verb::Input]),
        }],
        input: Vec::new(),
        knows_reader: false,
        // It takes none.
        input_need: Need::of(&[Verb::Input]),
        methods: vec![
            // Whoever may bind a pane may report for it, as in 1.x.
            method(ADD, Effect::Write, Verb::Bind, Repeat::Once),
            method(READ, Effect::Read, Verb::Observe, Repeat::Safe),
            typed(TELL, Repeat::Safe),
            typed(STOP, Repeat::Once),
        ],
        events: vec![EventSpec {
            name: named(RECORDED),
            need: Need::of(&[Verb::Observe]),
            schema: None,
        }],
        size: SizeUnit::None,
        uses_ssh_keys: false,
        facts: Facts {
            placeable: false,
            needs_binding: true,
            can_be_bound_to: false,
            can_run_again: false,
            controllable: false,
            ends_with: EndsWith::Server,
            holds_server: false,
            converses: false,
        },
    }
}

/// What it is called.
pub(super) fn name() -> CreatorName {
    named(CREATOR)
}

impl<R: Reach> Agents<R> {
    pub(super) fn new(settings: Current, reach: R) -> Self {
        Self {
            settings,
            reach: Arc::new(reach),
            sessions: Mutex::default(),
            newest: Mutex::default(),
            total: Total::default(),
        }
    }

    fn records(&self) -> RecordRing {
        RecordRing::new(self.settings.now().agent_log)
    }

    fn holds(
        &self,
        key: (BlockKey, RunId),
        port: BlockPort,
        log: Log,
    ) -> Result<Started, StartFailed> {
        let out = port.stream(CONVERSATION).map_err(failed)?;
        port.status(log.status());
        let mut talking = Talking::new(port.clone(), out);
        // It may have waited in the server process before.
        talking.is_asking = log.is_asking();
        let io = Arc::new_cyclic(|me| Session {
            me: me.clone(),
            talking: Mutex::new(talking),
            port,
            log: Mutex::new(log),
            is_carried: watch::Sender::new(false),
            reach: self.reach.clone(),
            looks: tokio::sync::Mutex::default(),
            stops: tokio::sync::Mutex::default(),
        });
        lock(&self.sessions).insert(key, Arc::downgrade(&io));
        Ok(started(io))
    }

    /// The session of a block of this creator.
    fn session(&self, block: BlockKey) -> Option<Arc<Session<R>>> {
        let sessions = lock(&self.sessions);
        let runs = sessions.range((block, RunId(0))..=(block, RunId(u64::MAX)));
        let newest = runs.rev().find_map(|(_, session)| session.upgrade());
        drop(sessions);
        newest
    }

    fn begin(&self, start: &Start, port: BlockPort) -> Result<Started, StartFailed> {
        let key = (start.block.block, start.run);
        let mut sessions = lock(&self.sessions);
        sessions.retain(|_, session| session.strong_count() > 0);
        if let Some(running) = sessions.get(&key).and_then(Weak::upgrade) {
            return Ok(started(running));
        }
        let options = &start.options;
        if *options.format != *OPTIONS {
            return Err(failed(format!("its options are {OPTIONS}")));
        }
        let about: About = serde_json::from_slice(&options.bytes).map_err(failed)?;
        about.check().map_err(failed)?;
        let log = Log::new(about, self.records(), Arc::clone(&self.total));
        // Whose it is stands in there, and may be too long.
        log.status().check().map_err(failed)?;
        if sessions.len() >= MOST_SESSIONS {
            end_oldest(&mut sessions)?;
        }
        drop(sessions);
        self.holds(key, port, log)
    }

    fn go_on(&self, resume: &Resume, port: BlockPort) -> Result<Started, StartFailed> {
        let state = &resume.carried.state;
        let log = Log::read(state, self.records(), Arc::clone(&self.total));
        let log = log.map_err(failed)?;
        let key = (resume.start.block.block, resume.start.run);
        self.holds(key, port, log)
    }
}

impl<R: Reach> Hears for Agents<R> {
    fn newest_in(&self, host: BlockKey, session: Option<BlockKey>) {
        let mut newest = lock(&self.newest);
        let had = match session {
            Some(session) => newest.insert(host, session),
            None => newest.remove(&host),
        };
        drop(newest);
        let had = had.filter(|had| Some(*had) != session);
        if let Some(had) = had.and_then(|had| self.session(had)) {
            had.is_not_newest_in(host);
        }
        if let Some(session) = session.and_then(|session| self.session(session)) {
            session.is_newest_in(host);
        }
    }

    fn may_be_reached(&self) {
        // Each is looked for later, so nothing asks for the newest meanwhile.
        for newest in lock(&self.newest).values() {
            if let Some(session) = self.session(*newest) {
                session.look_soon();
            }
        }
    }
}

/// Make room for another session.
fn end_oldest<R: Reach>(sessions: &mut Sessions<R>) -> Result<(), StartFailed> {
    let ended = sessions.iter().filter_map(|(key, session)| {
        let session = session.upgrade()?;
        let ended = lock(&session.log).ended()?;
        Some((ended, *key, session))
    });
    let Some((_, key, session)) = ended.min_by_key(|(ended, key, _)| (*ended, *key)) else {
        // Of a start that failed, people see the stage.
        return Err(StartFailed {
            stage: format!("{MOST_SESSIONS} agents have a session"),
            errno: None,
            why: String::new(),
        });
    };
    sessions.remove(&key);
    session.port.ended(Outcome::Finished { ok: true });
    Ok(())
}

fn started<R: Reach>(io: Arc<Session<R>>) -> Started {
    Started {
        io,
        fast: None,
        proc: None,
    }
}

/// What agents' sessions say of themselves.
pub(super) fn declaration() -> Declaration {
    Declaration {
        name: name(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        contract: CONTRACT,
        requires: BTreeSet::new(),
        takes_flavors: false,
        flavors: vec![flavor()],
        methods: Vec::new(),
    }
}

impl<R: Reach> Creator for Agents<R> {
    fn declare(&self) -> Declaration {
        declaration()
    }

    /// Everything it has was started by core.
    fn registered(&self, core: CreatorPort) {
        core.list_done();
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        ready(self.begin(&start, core))
    }

    fn review(&self, _: &FlavorName, _: &Opaque, _: Option<&Opaque>) -> Result<Review, Refused> {
        Err(Refused::new("an agent's session is not started again"))
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        ready(self.go_on(&resume, core))
    }

    fn call(&self, call: Call) -> Local<Result> {
        ready(Err(no_such_method(&call)))
    }
}

fn no_such_method(call: &Call) -> CallFailed {
    Refused::new(format!("no method {}", call.method)).into()
}

impl<R: Reach> Session<R> {
    /// Wait until it is not on its way to the next server process, as that did
    /// not come after all. When it does come, whoever asks loses this one and
    /// asks that one.
    fn back(&self) -> impl Future<Output = Result<Arc<Self>, Refused>> + use<R> {
        let me = self.me.clone();
        let mut is_carried = self.is_carried.subscribe();
        async move {
            let gone = || Refused::new("it is gone");
            let back = is_carried.wait_for(|is_carried| !is_carried).await;
            back.map_err(|_| gone())?;
            me.upgrade().ok_or_else(gone)
        }
    }

    fn add_later(&self, call: Call) -> Local<Result> {
        let back = self.back();
        Box::pin(async move { back.await?.add(&call) })
    }

    fn add(&self, call: &Call) -> Result {
        let Some(operation) = call.operation else {
            return Err(Refused::new("it does more than read").into());
        };
        let bytes = args(call, RECORDS)?;
        let mut log = lock(&self.log);
        if let Some(had) = log.had(operation) {
            return json(ADDED, &had);
        }
        let before = log.says().clone();
        let (added, lines) = log.add(operation, bytes)?;
        let status = (*log.says() != before).then(|| log.status());
        let is_asking = log.is_asking();
        drop(log);
        self.is_asking(is_asking);
        if let Some(status) = status {
            self.port.status(status);
        }
        for line in lines {
            let record = Opaque {
                format: RECORDS.into(),
                bytes: line,
            };
            self.port.event(named(RECORDED), record);
        }
        json(ADDED, &added)
    }

    fn read(&self, call: &Call) -> Result {
        let read = serde_json::from_slice(args(call, READ_ARGS)?);
        let read = read.map_err(|why| Refused::new(why.to_string()))?;
        let page = lock(&self.log).page(read);
        json(PAGE, &page.map_err(|why| Refused::new(why.to_string()))?)
    }
}

impl<R: Reach> BlockIo for Session<R> {
    fn input(&self, _: Input) -> Option<InputVerdict> {
        Some(InputVerdict::NotTaken)
    }

    fn resize(&self, _: Size) -> Result<(), Refused> {
        Err(Refused::new("it has no size"))
    }

    fn call(&self, call: Call) -> Local<Result> {
        ready(match call.method.as_str() {
            ADD if *self.is_carried.borrow() => return self.add_later(call),
            ADD => self.add(&call),
            READ => self.read(&call),
            TELL => return self.tell(call),
            STOP => return self.stop_agent(call),
            _ => Err(no_such_method(&call)),
        })
    }

    fn answer(&self, answer: Answer) -> Local<AnswerVerdict> {
        self.takes_answer(answer)
    }

    fn watched(&self, output: &Tag, watched: bool) {
        if output.as_str() == CONVERSATION {
            self.is_watched(watched);
        }
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        ready(Ok(None))
    }

    fn stop(&self, _: Stop) {
        self.ends_talk();
        self.port.ended(Outcome::Finished { ok: true });
    }

    fn closed(&self, _: Gone) {
        self.ends_talk();
        self.port.ended(Outcome::Finished { ok: true });
    }

    fn view(&self, view: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        self.shows(&view)
    }

    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        let state = lock(&self.log).write();
        ready(
            state
                .map_err(|why| Refused::new(why.to_string()))
                .map(|state| {
                    self.is_carried.send_replace(true);
                    self.hands_over();
                    let me = self.me.clone();
                    let hold = Hold::new(move || {
                        if let Some(me) = me.upgrade() {
                            me.is_carried.send_replace(false);
                        }
                    });
                    Some(Carried {
                        state,
                        fds: Vec::new(),
                        hold,
                    })
                }),
        )
    }
}
