//! The creator `phux.agent`: the session of an agent, for each block.
//!
//! What runs an agent adds records to it, and anyone who may look reads them.
//! The records, their check and how many are kept are those of a 1.x agent
//! session. It has no process: it is there until its block goes, which is
//! bound to the block that the agent runs in.

mod host;
mod log;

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
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, CONTRACT, Call, CallFailed, Carried, Creator,
    CreatorPort, Declaration, Effect, EventSpec, Flavor, Gone, Hold, Input, InputVerdict, Local,
    MethodSpec, Need, OpenView, Refused, Repeat, Resume, Review, Size, SizeUnit, Start,
    StartFailed, Started, Stop, ViewFailed, ViewStart,
};
use serde::Serialize;
use tokio::sync::watch;

pub(super) use self::host::Told;
use self::log::{Log, Total};
use super::settings::Current;
use super::terminal::named;

/// Most sessions at a time. One whose agent said that it is over makes room.
const MOST_SESSIONS: usize = 256;

type Result<T = Opaque, E = CallFailed> = std::result::Result<T, E>;

/// See the [module](self).
#[derive(Debug)]
pub(super) struct Agents {
    settings: Current,
    /// Those that are not over, so that a start that is repeated finds its own.
    sessions: Mutex<Sessions>,
    total: Total,
}

type Sessions = BTreeMap<(BlockKey, RunId), Weak<Session>>;

/// One session.
#[derive(Debug)]
struct Session {
    me: Weak<Self>,
    port: BlockPort,
    log: Mutex<Log>,
    /// It is on its way to the next server process.
    is_carried: watch::Sender<bool>,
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

fn flavor() -> Flavor {
    Flavor {
        name: named(SESSION),
        other_names: Vec::new(),
        title: "Agent session".to_owned(),
        opens: true,
        open_need: Need::of(&[Verb::Create]),
        options_schema: None,
        options_format: named(OPTIONS),
        outputs: Vec::new(),
        input: Vec::new(),
        knows_reader: false,
        // It takes none.
        input_need: Need::of(&[Verb::Input]),
        methods: vec![
            // Whoever may bind a pane may report for it, as in 1.x.
            method(ADD, Effect::Write, Verb::Bind, Repeat::Once),
            method(READ, Effect::Read, Verb::Observe, Repeat::Safe),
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

impl Agents {
    pub(super) fn new(settings: Current) -> Self {
        Self {
            settings,
            sessions: Mutex::default(),
            total: Total::default(),
        }
    }

    pub(super) fn name() -> CreatorName {
        named(CREATOR)
    }

    fn records(&self) -> RecordRing {
        RecordRing::new(self.settings.now().agent_log)
    }

    fn holds(&self, key: (BlockKey, RunId), port: BlockPort, log: Log) -> Started {
        port.status(log.status());
        let io = Arc::new_cyclic(|me| Session {
            me: me.clone(),
            port,
            log: Mutex::new(log),
            is_carried: watch::Sender::new(false),
        });
        lock(&self.sessions).insert(key, Arc::downgrade(&io));
        started(io)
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
        if about.provider.trim().is_empty() {
            return Err(failed("it does not say what runs the agent"));
        }
        let log = Log::new(about, self.records(), Arc::clone(&self.total));
        // Whose it is stands in there, and may be too long.
        log.status().check().map_err(failed)?;
        if sessions.len() >= MOST_SESSIONS {
            end_oldest(&mut sessions)?;
        }
        drop(sessions);
        Ok(self.holds(key, port, log))
    }

    fn go_on(&self, resume: &Resume, port: BlockPort) -> Result<Started, StartFailed> {
        let state = &resume.carried.state;
        let log = Log::read(state, self.records(), Arc::clone(&self.total));
        let log = log.map_err(failed)?;
        let key = (resume.start.block.block, resume.start.run);
        Ok(self.holds(key, port, log))
    }
}

/// Make room for another session.
fn end_oldest(sessions: &mut Sessions) -> Result<(), StartFailed> {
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

fn started(io: Arc<Session>) -> Started {
    Started {
        io,
        fast: None,
        proc: None,
    }
}

/// What agents' sessions say of themselves.
pub(super) fn declaration() -> Declaration {
    Declaration {
        name: Agents::name(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        contract: CONTRACT,
        requires: BTreeSet::new(),
        takes_flavors: false,
        flavors: vec![flavor()],
        methods: Vec::new(),
    }
}

impl Creator for Agents {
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

impl Session {
    /// Add it when the next server process did not come after all. When it does
    /// come, whoever asks loses this one and asks that one.
    fn add_later(&self, call: Call) -> Local<Result> {
        let me = self.me.clone();
        let mut is_carried = self.is_carried.subscribe();
        Box::pin(async move {
            let gone = || Refused::new("it is gone");
            let back = is_carried.wait_for(|is_carried| !is_carried).await;
            back.map_err(|_| gone())?;
            me.upgrade().ok_or_else(gone)?.add(&call)
        })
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
        let before = log.says();
        let (added, lines) = log.add(operation, bytes)?;
        let status = (log.says() != before).then(|| log.status());
        drop(log);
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

impl BlockIo for Session {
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
            _ => Err(no_such_method(&call)),
        })
    }

    fn answer(&self, _: Answer) -> Local<AnswerVerdict> {
        ready(AnswerVerdict::TooLate)
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        ready(Ok(None))
    }

    fn stop(&self, _: Stop) {
        self.port.ended(Outcome::Finished { ok: true });
    }

    fn closed(&self, _: Gone) {
        self.port.ended(Outcome::Finished { ok: true });
    }

    fn view(&self, _: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        ready(Err(ViewFailed::NoFormat))
    }

    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        let state = lock(&self.log).write();
        ready(
            state
                .map_err(|why| Refused::new(why.to_string()))
                .map(|state| {
                    self.is_carried.send_replace(true);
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
