//! The creator, and one chat as the server reaches it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::mem::ManuallyDrop;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use phux_core::PrincipalId;
use phux_core::block::{
    Attribution, BlockKey, EndsWith, Facts, FlavorName, Opaque, Open, Outcome, Party, RunId,
};
use phux_protocol::kinds::Verb;
use phux_protocol::v2::host::{JSON, TEXT};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockArg, BlockIo, BlockPort, CONTRACT, Call, CallFailed, Carried,
    Creator, CreatorPort, Declaration, Delivery, Effect, EventSpec, Flavor, Gone, Hold, Input,
    InputVerdict, Local, MAX_TELL_BYTES, MethodSpec, NamedBlock, Need, NewSnapshot, OpenView,
    OutputSpec, Refused, Repeat, Resume, Review, Size, SizeUnit, Start, StartFailed, StartSummary,
    Started, Stop, TELL, TELL_FORMAT, TOLD_FORMAT, Tell, TellResult, ViewFailed, ViewStart,
    tell_spec,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::log::{Asked, Log, ToPost};
use crate::page::page;
use crate::{
    ADD, CHAT, CREATOR, HEARD, Heard, MEMBER, Member, OPTIONS, PAGE, READ, READ_ARGS, REMOVE, SAID,
    What, plain,
};

/// The output that shows it.
const SHOWN: &str = "page";
const MARKDOWN: &str = "text/markdown";
/// How it is kept which file a chat has: [`Kept`] as JSON.
const KEPT: &str = "chat.kept/1";
/// Most agents in one chat, as many as one letter goes to.
const MOST_MEMBERS: usize = 32;
/// What was said this long ago is given to the agents again after a restart.
/// They get it only once. A chat that goes on under another number gives them
/// nothing again: it would be another letter.
const POSTS_AGAIN: SignedDuration = SignedDuration::from_mins(60);
/// How often a letter is tried, and how long it waits in between.
const TRIES: u32 = 5;
const TRIES_EVERY: Duration = Duration::from_secs(3);

type Result<T = Opaque, E = CallFailed> = std::result::Result<T, E>;

/// Most bytes of a letter's body.
pub const MOST_LETTER_BYTES: usize = 64 * 1024;

/// Something said in a chat, as a letter to the agents in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mail {
    /// The chat: `@7`.
    pub from: String,
    /// Each agent.
    pub to: Vec<String>,
    /// Who said it, and what: at most [`MOST_LETTER_BYTES`]. Only the first
    /// line begins at the margin, so nobody writes a line that looks like
    /// another one's.
    pub body: String,
    /// Which letter it is. Sent again, also after a restart, it is the same.
    /// Whoever says something chooses the operation and may use one twice, so
    /// the time is in it too.
    pub id: String,
}

/// Brings letters to agents. It may take its time.
pub trait Post: Send + Sync + Debug {
    /// Bring one.
    ///
    /// # Errors
    ///
    /// Why it could not be brought.
    fn send(&self, mail: Mail) -> Result<(), String>;
}

/// Makes chats. See the [crate].
#[derive(Debug)]
pub struct Chats {
    dir: PathBuf,
    owner: String,
    post: Arc<dyn Post>,
    /// Those that run, so that a start that is repeated finds its own.
    rooms: Mutex<BTreeMap<(BlockKey, RunId), Weak<Room>>>,
}

/// Which file a chat has.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Kept {
    log: BlockKey,
}

/// A chat that runs.
#[derive(Debug)]
struct Room {
    me: Weak<Self>,
    block: BlockKey,
    at: String,
    owner: String,
    port: BlockPort,
    zone: TimeZone,
    /// Held while something is added, and for good once the next server process
    /// has the file.
    log: Arc<tokio::sync::Mutex<Log>>,
    posts: mpsc::UnboundedSender<ToPost>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ready<T: 'static>(value: T) -> Local<T> {
    Box::pin(std::future::ready(value))
}

/// A name of this crate's own.
fn named<T: FromStr>(text: &str) -> T {
    let name = text.parse();
    name.unwrap_or_else(|_| unreachable!("{text} is a good name"))
}

fn json(format: &str, value: &impl Serialize) -> Result<Opaque, Refused> {
    let bytes = serde_json::to_vec(value).map_err(|why| Refused::new(why.to_string()))?;
    Ok(Opaque {
        format: format.into(),
        bytes: bytes.into(),
    })
}

fn read<T: DeserializeOwned>(from: &Opaque, format: &str) -> Result<T, Refused> {
    if *from.format != *format {
        return Err(Refused::new(format!("this takes {format}")));
    }
    serde_json::from_slice(&from.bytes).map_err(|why| Refused::new(why.to_string()))
}

fn failed(stage: &str, why: &impl ToString) -> StartFailed {
    StartFailed {
        stage: stage.to_owned(),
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
        timeout_ms: 30_000,
    }
}

fn flavor() -> Flavor {
    let tell = tell_spec().unwrap_or_else(|_| unreachable!("{TELL} is a good name"));
    Flavor {
        name: named(CHAT),
        other_names: Vec::new(),
        title: "Chat".to_owned(),
        opens: true,
        open_need: Need::of(&[Verb::Create]),
        options_schema: None,
        options_format: named(OPTIONS),
        outputs: vec![OutputSpec {
            name: named(SHOWN),
            delivery: Delivery::Snapshot,
            formats: vec![named(MARKDOWN)],
            watch: Need::of(&[Verb::Observe]),
        }],
        input: Vec::new(),
        input_need: Need::of(&[Verb::Input]),
        methods: vec![
            tell,
            method(READ, Effect::Read, Verb::Observe, Repeat::Safe),
            method(TEXT, Effect::Read, Verb::Observe, Repeat::Safe),
            // It brings words into an agent, which is not for a guest to do, and
            // for others only where they may say something themselves.
            MethodSpec {
                names: Some(BlockArg {
                    arg: named("block"),
                    need: Need::of(&[Verb::Input]),
                    ties: false,
                }),
                on_session: false,
                ..method(ADD, Effect::Write, Verb::Organize, Repeat::Once)
            },
            method(REMOVE, Effect::Write, Verb::Organize, Repeat::Once),
        ],
        events: vec![EventSpec {
            name: named(SAID),
            need: Need::of(&[Verb::Observe]),
            schema: None,
        }],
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
            converses: true,
        },
    }
}

impl Chats {
    /// Chats whose files are in `dir`. What the owner says there is by `owner`.
    #[must_use]
    pub fn new(dir: PathBuf, owner: &str, post: Arc<dyn Post>) -> Self {
        Self {
            dir,
            owner: plain(owner),
            post,
            rooms: Mutex::default(),
        }
    }

    fn begin(
        &self,
        start: &Start,
        before: Option<BlockKey>,
        port: BlockPort,
    ) -> Result<Started, StartFailed> {
        let me = start.block.block;
        let key = (me, start.run);
        let mut rooms = lock(&self.rooms);
        rooms.retain(|_, room| room.strong_count() > 0);
        if let Some(room) = rooms.get(&key).and_then(Weak::upgrade) {
            return Ok(started(room));
        }
        let opened = Log::open(&self.dir, me, before);
        let (log, old) = opened.map_err(|why| failed("its file can't be read", &why))?;
        let kept = json(KEPT, &Kept { log: me }).map_err(|why| failed("options", &why.why))?;
        port.keep(kept);
        let at = start
            .alias
            .map_or_else(|| me.to_string(), |at| at.to_string());
        let (posts, letters) = mpsc::unbounded_channel();
        let again = Timestamp::now() - POSTS_AGAIN;
        for post in old.into_iter().filter(|post| post.line.at > again) {
            drop(posts.send(post));
        }
        tokio::task::spawn_local(bring(letters, at.clone(), Arc::clone(&self.post)));
        let room = Arc::new_cyclic(|weak| Room {
            me: weak.clone(),
            block: me,
            at,
            owner: self.owner.clone(),
            port,
            zone: TimeZone::system(),
            log: Arc::new(tokio::sync::Mutex::new(log)),
            posts,
        });
        if let Ok(log) = room.log.try_lock() {
            room.show(&log);
        }
        rooms.insert(key, Arc::downgrade(&room));
        drop(rooms);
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

/// What the agents read of it, all of it or where to read the rest.
fn letter(chat: &str, seq: u64, by: &str, text: &str) -> String {
    let mut body = format!("{by}: {}", text.trim_end().replace('\n', "\n    "));
    if body.len() > MOST_LETTER_BYTES {
        let after = seq - 1;
        let rest =
            format!("\n[cut here; read it whole with `phux chat read {chat} --after {after}`]");
        body.truncate(body.floor_char_boundary(MOST_LETTER_BYTES - rest.len()));
        body.push_str(&rest);
    }
    body
}

/// Bring the letters of one chat, in order.
async fn bring(mut letters: mpsc::UnboundedReceiver<ToPost>, from: String, post: Arc<dyn Post>) {
    while let Some(ToPost {
        line,
        operation,
        to,
    }) = letters.recv().await
    {
        let What::Said(text) = line.what else {
            continue;
        };
        let mail = Mail {
            from: from.clone(),
            to: to.into_iter().map(|member| member.at).collect(),
            body: letter(&from, line.seq, &line.by, &text),
            id: format!("{operation} {}", line.at),
        };
        for tried in 1..=TRIES {
            let (post, mail) = (Arc::clone(&post), mail.clone());
            let sent = tokio::task::spawn_blocking(move || post.send(mail)).await;
            let Ok(Err(why)) = sent else { break };
            if tried == TRIES {
                tracing::warn!("what was said in {from} did not reach the agents in it: {why}");
                break;
            }
            tokio::time::sleep(TRIES_EVERY).await;
        }
    }
}

/// What chats say of themselves.
#[must_use]
pub fn declaration() -> Declaration {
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

impl Creator for Chats {
    fn declare(&self) -> Declaration {
        declaration()
    }

    /// Everything it has was started by core.
    fn registered(&self, core: CreatorPort) {
        core.list_done();
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        ready(self.start_now(&start, core))
    }

    fn review(
        &self,
        _: &FlavorName,
        options: &Opaque,
        _: Option<&Opaque>,
    ) -> Result<Review, Refused> {
        read::<serde_json::Map<_, _>>(options, OPTIONS)?;
        Ok(Review {
            options: options.clone(),
            summary: StartSummary::default(),
            needs_owner: false,
        })
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        // It may be this process that had it.
        lock(&self.rooms).remove(&(resume.start.block.block, resume.start.run));
        ready(self.begin(&resume.start, None, core))
    }

    fn call(&self, call: Call) -> Local<Result> {
        ready(Err(no_such_method(&call)))
    }
}

impl Chats {
    fn start_now(&self, start: &Start, core: BlockPort) -> Result<Started, StartFailed> {
        let options = read::<serde_json::Map<_, _>>(&start.options, OPTIONS);
        options.map_err(|why| failed("options", &why.why))?;
        let kept = start.saved.as_ref().map(|saved| read::<Kept>(saved, KEPT));
        let kept = kept
            .transpose()
            .map_err(|why| failed("options", &why.why))?;
        self.begin(start, kept.map(|kept| kept.log), core)
    }
}

fn no_such_method(call: &Call) -> CallFailed {
    Refused::new(format!("no method {}", call.method)).into()
}

impl Room {
    fn show(&self, log: &Log) {
        let Ok(shown) = self.port.snapshot(SHOWN) else {
            return;
        };
        shown.set(NewSnapshot {
            format: named(MARKDOWN),
            size: None,
            body: page(log, &self.at, &self.zone).into_bytes().into(),
        });
    }

    /// Who that is, in words that nobody chose for themselves.
    fn name_of(&self, from: &Attribution, members: &[Member]) -> (String, Option<BlockKey>) {
        let party = from.party.known();
        let block = match party {
            Some(Party::Block(block)) => Some(block.block),
            _ => None,
        };
        let member = members.iter().find(|member| Some(member.block) == block);
        let name = match (&from.label, member, party) {
            (_, Some(member), _) => member.at.clone(),
            (Some(label), ..) => plain(label).replace('\n', " "),
            // A person there and a program can't be told apart.
            (None, None, Some(Party::Block(_))) => format!("{} (from a pane)", self.owner),
            (None, None, Some(Party::Principal(Open::Known(PrincipalId::Owner)))) => {
                self.owner.clone()
            }
            _ => "a paired device".to_owned(),
        };
        (name, block)
    }

    fn add(&self, log: &mut Log, call: &Call) -> Result {
        let Some(operation) = call.operation else {
            return Err(Refused::new("it does more than read").into());
        };
        let told = || Ok(json(TOLD_FORMAT, &TellResult::Accepted)?);
        if log.had(operation) {
            return told();
        }
        let what = match call.method.as_str() {
            TELL => What::Said(said(&call.args)?),
            ADD => What::Added(self.member(log, call)?),
            REMOVE => What::Removed(is_in(log, &read(&call.args, MEMBER)?)?),
            _ => return Err(no_such_method(call)),
        };
        let (by, from) = self.name_of(&call.from, log.members());
        let asked = Asked {
            by,
            from,
            operation,
        };
        let (line, post) = log.add(asked, what).map_err(|why| CallFailed::Failed {
            why: why.to_string(),
        })?;
        if let Some(post) = post {
            drop(self.posts.send(post));
        }
        self.show(log);
        let heard = Heard {
            seq: line.seq,
            by: line.by,
        };
        self.port.event(named(SAID), json(HEARD, &heard)?);
        told()
    }

    /// Where its mail goes is the server's word, whatever the arguments say.
    fn member(&self, log: &Log, call: &Call) -> Result<Member, Refused> {
        let names = call.names;
        let NamedBlock { block, alias } =
            names.ok_or_else(|| Refused::new("the server names no block"))?;
        let at = alias.to_string();
        let member = Member { block, at };
        if member.block == self.block {
            return Err(Refused::new("a chat can't be in itself"));
        }
        if log.members().iter().any(|one| one.block == member.block) {
            return Err(Refused::new(format!("{} is in it already", member.at)));
        }
        if log.members().len() == MOST_MEMBERS {
            return Err(Refused::new(format!(
                "it has {MOST_MEMBERS} agents already"
            )));
        }
        Ok(member)
    }
}

fn read_page(log: &mut Log, args: &Opaque) -> Result {
    let page = log.page(read(args, READ_ARGS)?);
    let page = page.map_err(|why| CallFailed::Failed {
        why: why.to_string(),
    })?;
    Ok(json(PAGE, &page)?)
}

/// All that was said, for a search.
fn read_text(log: &mut Log, args: &Opaque) -> Result {
    let text = log.text(read(args, JSON)?);
    let text = text.map_err(|why| CallFailed::Failed {
        why: why.to_string(),
    })?;
    Ok(json(JSON, &text)?)
}

/// What somebody says.
fn said(args: &Opaque) -> Result<String, Refused> {
    let tell: Tell = read(args, TELL_FORMAT)?;
    if tell.text.len() > MAX_TELL_BYTES {
        let why = format!("it is longer than {} KiB", MAX_TELL_BYTES / 1024);
        return Err(Refused::new(why));
    }
    let text = plain(&tell.text);
    if text.trim().is_empty() {
        return Err(Refused::new("there is nothing in it to read"));
    }
    Ok(text)
}

/// The member that is there, by what it was called when it was added.
fn is_in(log: &Log, named: &Member) -> Result<Member, Refused> {
    let mut members = log.members().iter();
    let member = members.find(|one| one.block == named.block).cloned();
    member.ok_or_else(|| Refused::new(format!("{} is not in it", plain(&named.at))))
}

impl BlockIo for Room {
    fn input(&self, _: Input) -> Option<InputVerdict> {
        Some(InputVerdict::NotTaken)
    }

    fn resize(&self, _: Size) -> Result<(), Refused> {
        Err(Refused::new("it has no size"))
    }

    /// What was begun is finished, also when nobody waits for it any more.
    fn call(&self, call: Call) -> Local<Result> {
        let me = self.me.clone();
        let log = Arc::clone(&self.log);
        Box::pin(async move {
            let mut log = log.lock_owned().await;
            let me = me.upgrade().ok_or_else(|| Refused::new("it is gone"))?;
            let done = tokio::task::spawn_blocking(move || match call.method.as_str() {
                READ => read_page(&mut log, &call.args),
                TEXT => read_text(&mut log, &call.args),
                _ => me.add(&mut log, &call),
            });
            done.await.map_err(|why| CallFailed::Unknown {
                why: why.to_string(),
            })?
        })
    }

    fn answer(&self, _: Answer) -> Local<AnswerVerdict> {
        ready(AnswerVerdict::TooLate)
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        ready(json(KEPT, &Kept { log: self.block }).map(Some))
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

    /// Its file is the next server process's from here on. So whoever says
    /// something meanwhile waits: until it is given back, or to ask that one.
    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        let kept = json(KEPT, &Kept { log: self.block });
        let log = Arc::clone(&self.log);
        Box::pin(async move {
            // Not let go when the run is taken, but only when it is given back.
            let held = ManuallyDrop::new(log.lock_owned().await);
            Ok(Some(Carried {
                state: kept?,
                fds: Vec::new(),
                hold: Hold::new(move || drop(ManuallyDrop::into_inner(held))),
            }))
        })
    }
}
