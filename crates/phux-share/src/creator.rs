//! The block. What takes time is done on a thread of its own, so a slow disk
//! holds up nobody but who asked.

mod state;
mod table;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use phux_core::block::{BlockKey, FlavorName, Opaque, Outcome, RunId};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, Call, CallFailed, Carried, Creator, CreatorPort,
    Declaration, Gone, Hold, Input, InputVerdict, Local, OpenView, Refused, Resume, Review, Size,
    Start, StartFailed, StartSummary, Started, Stop, Tag, ViewFailed, ViewStart,
};
use tokio::sync::Notify;

use self::state::{Asked, State};
use crate::declare::{PAGE, declaration, named};
use crate::folder::{Folder, No};
use crate::words::{CHANGES, JSON, LONGEST_WAIT_SECS, Options, Since};

/// How often a share that somebody looks at is looked through for what other
/// programs did.
const LOOKS_EVERY: Duration = Duration::from_secs(2);

type Runs = BTreeMap<(BlockKey, RunId), Weak<Share>>;

/// Makes shares.
#[derive(Debug, Default)]
pub struct Shares {
    /// Those there are, so that a start that is repeated finds its own.
    runs: Arc<Mutex<Runs>>,
}

/// One of them.
#[derive(Debug)]
pub(crate) struct Share {
    me: Weak<Self>,
    folder: Folder,
    port: BlockPort,
    state: Mutex<State>,
    is_shown: AtomicBool,
    /// How many wait for a change.
    waiting: std::sync::atomic::AtomicUsize,
    is_over: AtomicBool,
    /// Another server process has it, or will.
    is_carried: tokio::sync::watch::Sender<bool>,
    /// There is a change, or it is over.
    news: tokio::sync::watch::Sender<u64>,
    /// Somebody looks now, or it is over.
    wake: Arc<Notify>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ready<T: 'static>(value: T) -> Local<T> {
    Box::pin(std::future::ready(value))
}

/// The record of the run keeps the stage alone, so that says why too.
fn failed(No(why): No) -> StartFailed {
    StartFailed {
        stage: why.clone(),
        errno: None,
        why,
    }
}

impl From<No> for CallFailed {
    fn from(No(why): No) -> Self {
        Refused::new(why).into()
    }
}

fn over() -> No {
    No::new("this folder is not shared any more")
}

/// Do what waits for a disk.
async fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, No> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|why| No::new(format!("it broke: {why}")))
}

fn options(said: &Opaque) -> Result<Options, No> {
    if *said.format != *JSON {
        return Err(No::new(format!("its options are {JSON}")));
    }
    serde_json::from_slice(&said.bytes).map_err(|why| No::new(why.to_string()))
}

impl Shares {
    fn begin(
        &self,
        start: Start,
        port: BlockPort,
        carried: Option<Opaque>,
    ) -> Local<Result<Started, StartFailed>> {
        let key = (start.block.block, start.run);
        let runs = self.runs.clone();
        // One that comes from another server process is not the one here.
        let is_new = carried.is_none();
        let had = move |runs: &Runs| runs.get(&key).and_then(Weak::upgrade).filter(|_| is_new);
        Box::pin(async move {
            let there = had(&lock(&runs));
            if let Some(there) = there {
                return Ok(started(there));
            }
            let options = options(&start.options).map_err(failed)?;
            let opened = aside(move || {
                let home = std::env::var_os("HOME").map(PathBuf::from);
                let folder = Folder::open(&options, home.as_deref())?;
                let state = State::new(&folder, carried.as_ref())?;
                Ok((folder, state))
            });
            let opened = opened.await.and_then(|opened| opened);
            let (folder, state) = opened.map_err(failed)?;
            let share = Arc::new_cyclic(|me| Share {
                me: me.clone(),
                folder,
                port,
                state: Mutex::new(state),
                is_shown: AtomicBool::new(false),
                waiting: std::sync::atomic::AtomicUsize::new(0),
                is_over: AtomicBool::new(false),
                is_carried: tokio::sync::watch::Sender::new(false),
                news: tokio::sync::watch::Sender::new(0),
                wake: Arc::default(),
            });
            let mut runs = lock(&runs);
            runs.retain(|_, one| one.strong_count() > 0);
            // It was started again while the folder was opened.
            if let Some(there) = had(&runs) {
                return Ok(started(there));
            }
            runs.insert(key, Arc::downgrade(&share));
            drop(runs);
            tokio::task::spawn_local(follow(Arc::downgrade(&share), share.wake.clone()));
            Ok(started(share))
        })
    }
}

fn started(io: Arc<Share>) -> Started {
    Started {
        io,
        fast: None,
        proc: None,
    }
}

/// Look for what other programs did, as long as somebody wants to know.
async fn follow(share: Weak<Share>, wake: Arc<Notify>) {
    loop {
        let Some(it) = share.upgrade().filter(|it| !it.is_over.load(Relaxed)) else {
            return;
        };
        if !it.is_followed() {
            drop(it);
            wake.notified().await;
            continue;
        }
        let _ = aside(move || it.look()).await;
        // Whoever comes to look is not kept waiting for the next time.
        let _ = tokio::time::timeout(LOOKS_EVERY, wake.notified()).await;
    }
}

impl Creator for Shares {
    fn declare(&self) -> Declaration {
        declaration()
    }

    /// Everything it has was started by core.
    fn registered(&self, core: CreatorPort) {
        core.list_done();
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        self.begin(start, core, None)
    }

    fn review(&self, _: &FlavorName, said: &Opaque, _: Option<&Opaque>) -> Result<Review, Refused> {
        let folder = options(said).map_err(|No(why)| Refused::new(why))?.folder;
        Ok(Review {
            options: said.clone(),
            summary: StartSummary {
                directory: Some(folder.into()),
                note: Some("shares this folder again, with whoever may see the block".to_owned()),
                ..StartSummary::default()
            },
            needs_owner: false,
        })
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        self.begin(resume.start, core, Some(resume.carried.state))
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        ready(Err(
            Refused::new(format!("no method {}", call.method)).into()
        ))
    }
}

impl Share {
    fn is_followed(&self) -> bool {
        self.is_shown.load(Relaxed) || self.waiting.load(Relaxed) > 0
    }

    /// Look again, and tell whoever wants to know.
    fn look(&self) {
        let mut state = lock(&self.state);
        let is_news = state.look(&self.folder);
        if !is_news && self.is_shown.load(Relaxed) && state.is_undrawn() {
            self.draw(&mut state);
        }
        let last = state.last();
        drop(state);
        if is_news {
            self.tell(last);
        }
    }

    fn tell(&self, last: u64) {
        let body = format!(r#"{{"next":{last}}}"#);
        let body = Opaque {
            format: JSON.into(),
            bytes: body.into_bytes().into(),
        };
        self.port.event(named(crate::declare::CHANGED), body);
        self.news.send_replace(last);
        self.wake.notify_one();
    }

    fn draw(&self, state: &mut State) {
        if let Ok(page) = self.port.snapshot(PAGE) {
            page.set(state.draw(&self.folder));
        }
    }

    async fn changes(self: Arc<Self>, asked: Since, is_owner: bool) -> Result<Opaque, CallFailed> {
        let mut news = self.news.subscribe();
        let wait = Duration::from_secs(asked.wait_secs.min(LONGEST_WAIT_SECS).into());
        let until = tokio::time::Instant::now() + wait;
        loop {
            news.borrow_and_update();
            let it = self.clone();
            // Without a wait, what others did until now belongs to it too.
            let there = aside(move || {
                it.look();
                lock(&it.state).since(asked.after, is_owner)
            });
            let there = there.await?;
            if !there.changes.is_empty() || there.missed || asked.wait_secs == 0 {
                return Ok(state::json(&there)?);
            }
            self.waiting.fetch_add(1, Relaxed);
            self.wake.notify_one();
            let waits = Waits(&self);
            let came = tokio::time::timeout_at(until, news.changed()).await;
            drop(waits);
            if self.is_over.load(Relaxed) {
                return Err(over().into());
            }
            if came.is_err() {
                return Ok(state::json(&there)?);
            }
        }
    }

    /// Change something. While another server process may have it, this waits.
    async fn change(self: Arc<Self>, asked: Asked) -> Result<Opaque, CallFailed> {
        let asked = Arc::new(asked);
        loop {
            let (it, what) = (self.clone(), asked.clone());
            let done = aside(move || {
                let mut state = lock(&it.state);
                if it.is_over.load(Relaxed) {
                    return Some(Err(over()));
                }
                if *it.is_carried.borrow() {
                    return None;
                }
                let done = state.change(&it.folder, &what);
                let last = state.last();
                drop(state);
                if done.is_ok() {
                    it.tell(last);
                }
                Some(done)
            });
            if let Some(done) = done.await? {
                return Ok(done?);
            }
            let mut is_carried = self.is_carried.subscribe();
            let back = is_carried.wait_for(|is_carried| !is_carried).await;
            back.map_err(|_| over())?;
        }
    }

    fn end(&self) {
        if !self.is_over.swap(true, Relaxed) {
            self.news.send_replace(u64::MAX);
            self.wake.notify_one();
            self.port.ended(Outcome::Finished { ok: true });
        }
    }
}

/// One that waits for a change, until it is dropped.
struct Waits<'a>(&'a Share);

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        self.0.waiting.fetch_sub(1, Relaxed);
    }
}

impl BlockIo for Share {
    fn input(&self, _: Input) -> Option<InputVerdict> {
        Some(InputVerdict::NotTaken)
    }

    fn resize(&self, _: Size) -> Result<(), Refused> {
        Err(Refused::new("it has no size"))
    }

    fn watched(&self, _: &Tag, watched: bool) {
        self.is_shown.store(watched, Relaxed);
        self.wake.notify_one();
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        let Some(it) = self.me.upgrade().filter(|it| !it.is_over.load(Relaxed)) else {
            return ready(Err(over().into()));
        };
        if call.method.as_str() == CHANGES {
            let asked = state::args(&call.args);
            let is_owner = state::is_owner(&call.from);
            return Box::pin(async move { it.changes(asked?, is_owner).await });
        }
        Box::pin(async move {
            if call.operation.is_some() {
                return it.change(Asked::new(&call)?).await;
            }
            let read = aside(move || state::read(&it.folder, &call)).await?;
            Ok(read?)
        })
    }

    fn answer(&self, _: Answer) -> Local<AnswerVerdict> {
        ready(AnswerVerdict::TooLate)
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        ready(Ok(None))
    }

    fn stop(&self, _: Stop) {
        self.end();
    }

    fn closed(&self, _: Gone) {
        self.end();
    }

    fn view(&self, _: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        ready(Err(ViewFailed::NoFormat))
    }

    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        let Some(it) = self.me.upgrade() else {
            return ready(Ok(None));
        };
        Box::pin(async move {
            let me = Arc::downgrade(&it);
            let state = aside(move || {
                let state = lock(&it.state);
                it.is_carried.send_replace(true);
                state.write()
            });
            let state = state.await.and_then(|state| state);
            let hold = Hold::new(move || {
                if let Some(me) = me.upgrade() {
                    me.is_carried.send_replace(false);
                }
            });
            Ok(Some(Carried {
                state: state.map_err(|No(why)| Refused::new(why))?,
                fds: Vec::new(),
                hold,
            }))
        })
    }
}
