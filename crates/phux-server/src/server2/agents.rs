//! The creator `phux.agent`: the session of an agent, for each block.
//!
//! What runs an agent adds records to it, and anyone who may look reads them.
//! The records, their check and how many are kept are those of a 1.x agent
//! session. It has no process: it is there until its block goes, which is
//! bound to the block that the agent runs in.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use bytes::Bytes;
use phux_agent_session::session::record::{MAX_RECORD_BYTES, RecordError, validate};
use phux_agent_session::session::{RecordRing, StreamAsk, StreamEvidence};
use phux_core::OperationId;
use phux_core::block::{
    BlockKey, CreatorName, EndsWith, Facts, FlavorName, Opaque, Outcome, RunId,
};
use phux_protocol::kinds::Verb;
use phux_protocol::v2::Activity;
use phux_protocol::v2::agent::{
    ADD, ADDED, About, Added, CREATOR, Detail, OPTIONS, PAGE, Page, READ, READ_ARGS, RECORDED,
    RECORDS, Read, SESSION,
};
use phux_protocol::v2::terminal::Asked;
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, CONTRACT, Call, CallFailed, Carried, Creator,
    CreatorPort, Declaration, Effect, EventSpec, Flavor, Gone, Hold, Input, InputVerdict, Local,
    MethodSpec, Need, OpenView, Refused, Repeat, Resume, Review, Size, SizeUnit, Start,
    StartFailed, Started, Status, Stop, ViewFailed, ViewStart,
};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use super::settings::Current;
use super::terminal::named;
use crate::state::now_stamp;

/// How [`Kept`] goes to the next server process: a line of JSON, and then the
/// records.
const FORMAT: &str = "agent.carried/1";

/// Most bytes added at once.
const MOST_ADDED: usize = 64 * 1024;

/// About how many bytes of records go into one [`Page`].
const PAGE_BYTES: usize = 256 * 1024;

/// Most sessions at a time. Each has a log.
const MOST_SESSIONS: usize = 256;

/// Most additions of one session that are remembered.
const REMEMBERED: usize = 256;

type Result<T = Opaque, E = CallFailed> = std::result::Result<T, E>;

/// See the [module](self).
#[derive(Debug)]
pub(super) struct Agents {
    settings: Current,
    /// Those that are not over, so that a start that is repeated finds its own.
    sessions: Mutex<BTreeMap<(BlockKey, RunId), Weak<Session>>>,
}

/// One session.
#[derive(Debug)]
struct Session {
    me: Weak<Self>,
    port: BlockPort,
    kept: Mutex<Kept>,
    /// It is on its way to the next server process.
    is_carried: watch::Sender<bool>,
}

/// All that there is of one.
#[derive(Debug)]
struct Kept {
    head: Head,
    records: RecordRing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Head {
    says: Detail,
    /// The number of the last record.
    seq: u64,
    /// Its agent said that it is over, so nothing is added any more.
    #[serde(default)]
    ended: bool,
    /// What became of each addition, so that one that is sent again is not
    /// added twice.
    #[serde(default)]
    added: VecDeque<(OperationId, Added)>,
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
    pub(super) const fn new(settings: Current) -> Self {
        Self {
            settings,
            sessions: Mutex::new(BTreeMap::new()),
        }
    }

    pub(super) fn name() -> CreatorName {
        named(CREATOR)
    }

    fn records(&self) -> RecordRing {
        RecordRing::new(self.settings.now().agent_log)
    }

    fn holds(&self, key: (BlockKey, RunId), port: BlockPort, kept: Kept) -> Started {
        port.status(kept.status());
        let io = Arc::new_cyclic(|me| Session {
            me: me.clone(),
            port,
            kept: Mutex::new(kept),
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
        if sessions.len() >= MOST_SESSIONS {
            return Err(failed(format!("{MOST_SESSIONS} agents have a session")));
        }
        drop(sessions);
        let options = &start.options;
        if *options.format != *OPTIONS {
            return Err(failed(format!("its options are {OPTIONS}")));
        }
        let about: About = serde_json::from_slice(&options.bytes).map_err(failed)?;
        if about.provider.trim().is_empty() {
            return Err(failed("it does not say what runs the agent"));
        }
        let head = Head {
            says: Detail {
                about,
                activity: Activity::Unknown,
            },
            seq: 0,
            ended: false,
            added: VecDeque::new(),
        };
        let kept = Kept {
            head,
            records: self.records(),
        };
        // Whose it is stands in there, and may be too long.
        kept.status().check().map_err(failed)?;
        Ok(self.holds(key, port, kept))
    }

    fn go_on(&self, resume: &Resume, port: BlockPort) -> Result<Started, StartFailed> {
        let state = &resume.carried.state;
        let kept = Kept::read(state, self.records()).map_err(failed)?;
        let key = (resume.start.block.block, resume.start.run);
        Ok(self.holds(key, port, kept))
    }
}

fn started(io: Arc<Session>) -> Started {
    Started {
        io,
        fast: None,
        proc: None,
    }
}

impl Creator for Agents {
    fn declare(&self) -> Declaration {
        Declaration {
            name: Self::name(),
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

    fn review(&self, _: &FlavorName, _: &Opaque) -> Result<Review, Refused> {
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

impl Kept {
    fn status(&self) -> Status {
        Status {
            detail: serde_json::to_value(&self.head.says).ok(),
            ..Status::default()
        }
    }

    /// Check, number and keep some records, all or none. What they are not
    /// taken for is said as `record_invalid: ` or `overflow: ` and why.
    fn add(&mut self, bytes: &[u8]) -> Result<(Added, Vec<Bytes>), Refused> {
        let invalid = |why: RecordError| Refused::new(format!("record_invalid: {why}"));
        let full = |why: &str| Refused::new(format!("overflow: {why}"));
        if bytes.len() > MOST_ADDED {
            return Err(full("at most 64 KiB are added at once"));
        }
        let records = validate(bytes, self.head.ended).map_err(invalid)?;
        let ts_ms = now_stamp().as_millis();
        let mut seq = self.head.seq;
        let mut lines = Vec::with_capacity(records.len());
        let mut asks = None;
        for record in &records {
            let next = seq.checked_add(1);
            seq = next.ok_or_else(|| full("the session is out of numbers"))?;
            let line = record.stamp(seq, ts_ms);
            if line.len() > MAX_RECORD_BYTES {
                return Err(invalid(RecordError::Oversized { len: line.len() }));
            }
            lines.push(line);
        }
        let mut says = None;
        for (record, line) in records.iter().zip(&lines) {
            self.records.push(line.clone());
            self.head.ended |= record.ends_session();
            says = record.evidence().or(says);
            asks = record.ask().or(asks);
        }
        self.head.seq = seq;
        let says = says.map(|evidence| match evidence {
            StreamEvidence::Working => Activity::Working,
            StreamEvidence::Blocked => Activity::NeedsYou,
            StreamEvidence::Done => Activity::Done,
            StreamEvidence::Retract => Activity::Unknown,
        });
        if let Some(activity) = says {
            self.head.says.activity = activity;
        }
        let added = Added {
            seq,
            ts_ms,
            // The block is told neither that it rests nor that its session
            // is over.
            says: says.filter(|activity| *activity != Activity::Unknown),
            // One that others came after is over.
            asks: asks
                .filter(|_| says == Some(Activity::NeedsYou))
                .map(|ask| asked(ask, seq)),
        };
        Ok((added, lines))
    }

    fn page(&self, read: Read) -> Result<Page, serde_json::Error> {
        let kept = self.records.retained();
        let most = read.tail.map_or(kept, |tail| at_most(tail, kept));
        let new = read.after.map_or(kept, |after| {
            at_most(self.head.seq.saturating_sub(after), kept)
        });
        let count = most.min(new);
        let mut records = Vec::new();
        let mut bytes = 0;
        for line in self.records.records_from(kept - count) {
            bytes += line.len();
            // The first always fits.
            if bytes > PAGE_BYTES && !records.is_empty() {
                break;
            }
            records.push(serde_json::from_slice(line)?);
        }
        Ok(Page {
            about: self.head.says.about.clone(),
            before: self.head.seq - count as u64,
            more: records.len() < count,
            records,
        })
    }

    fn write(&self) -> Result<Opaque, serde_json::Error> {
        let mut bytes = serde_json::to_vec(&self.head)?;
        bytes.push(b'\n');
        for line in self.records.records() {
            bytes.extend_from_slice(line);
        }
        Ok(opaque(FORMAT, bytes))
    }

    /// Read what [`Self::write`] wrote, as far as it fits into `records`.
    fn read(state: &Opaque, mut records: RecordRing) -> Result<Self, String> {
        if *state.format != *FORMAT {
            return Err(format!("{} is not {FORMAT}", state.format));
        }
        let mut lines = state.bytes.split_inclusive(|byte| *byte == b'\n');
        let head = lines.next().unwrap_or_default();
        let head = serde_json::from_slice(head).map_err(|why| why.to_string())?;
        for line in lines {
            // Not a slice of the whole, which would then stay as long as it.
            records.push(Bytes::copy_from_slice(line));
        }
        Ok(Self { head, records })
    }
}

fn asked(ask: StreamAsk, seq: u64) -> Asked {
    let id = if ask.id.is_empty() {
        format!("record-{seq}")
    } else {
        ask.id
    };
    Asked {
        id,
        question: ask.question,
        suggestions: ask.suggestions,
    }
}

fn at_most(count: u64, most: usize) -> usize {
    usize::try_from(count).map_or(most, |count| count.min(most))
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
        let mut kept = lock(&self.kept);
        if let Some((_, had)) = kept.head.added.iter().find(|(id, _)| *id == operation) {
            return json(ADDED, had);
        }
        let before = kept.head.says.activity;
        let (added, lines) = kept.add(bytes)?;
        if kept.head.added.len() == REMEMBERED {
            kept.head.added.pop_front();
        }
        kept.head.added.push_back((operation, added.clone()));
        let status = (kept.head.says.activity != before).then(|| kept.status());
        drop(kept);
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
        let page = lock(&self.kept).page(read);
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
        let state = lock(&self.kept).write();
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
