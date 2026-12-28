//! A creator that shows what is typed into it.
//!
//! A plain character is shown at once, on the thread that brings it. Every
//! other piece goes through a queue, and nothing passes what is queued.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use phux_core::block::{EndsWith, Facts, FlavorName, Opaque, Outcome};
use phux_protocol::kinds::Verb;
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, Body, CONTRACT, Call, CallFailed, Carried, Creator,
    CreatorPort, Credits, Cut, CutWhy, Declaration, Delivery, Effect, Encoded, FastInput, FastPort,
    Flavor, Gone, Hold, Inline, Input, InputAct, InputClass, InputEncoder, InputError,
    InputVerdict, LaneGuard, Local, MethodSpec, Need, NotQueued, OpenView, OutputSpec, Prepared,
    Refused, Repeat, Resume, Review, Size, SizeUnit, Start, StartFailed, StartSummary, Started,
    Stop, StreamWriter, TypedLine, ViewFailed, ViewStart,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::{RunKey, bad_options, lock, named, now, opaque};

const OPTIONS: &str = "toy.echo/1";
const SCREEN: &str = "screen";
const TEXT: &str = "text/plain";
const SAVED: &str = "toy.echo-screen/1";
const CARRIED: &str = "toy.echo-carried/1";

/// The creator `toy.echo`.
#[derive(Debug, Default)]
pub struct Echo {
    runs: Arc<Mutex<BTreeMap<RunKey, Started>>>,
    began: AtomicUsize,
}

impl Echo {
    /// Its flavor.
    #[must_use]
    pub fn flavor() -> FlavorName {
        named("line")
    }

    /// Options that greet with `greeting`.
    #[must_use]
    pub fn options(greeting: &str) -> Opaque {
        opaque(OPTIONS, greeting.to_owned())
    }

    /// How many runs it really started, repeated requests not counted.
    #[must_use]
    pub fn began(&self) -> usize {
        self.began.load(Ordering::Relaxed)
    }

    /// Start a run, or say again what starting it gave.
    fn begin(
        &self,
        start: &Start,
        port: BlockPort,
        shown: Vec<u8>,
        seq: Option<u64>,
    ) -> Result<Started, StartFailed> {
        let key = (start.block.block, start.run);
        if let Some(started) = lock(&self.runs).get(&key) {
            return Ok(started.clone());
        }
        let screen = port
            .stream(SCREEN)
            .map_err(|e| bad_options(&e.to_string()))?;
        let mut screen = screen.after(seq.unwrap_or_default());
        if seq.is_none() && !shown.is_empty() {
            screen.write(shown.clone());
        }
        let kept = UnixStream::pair().map_err(|error| StartFailed {
            stage: "descriptors".to_owned(),
            errno: error.raw_os_error(),
            why: error.to_string(),
        })?;
        if seq.is_none() {
            self.began.fetch_add(1, Ordering::Relaxed);
        }
        let (queue, mut queued) = mpsc::channel::<Encoded>(QUEUE);
        let run = Arc::new(Run {
            key,
            port,
            screen: Arc::new(Mutex::new(Screen {
                writer: screen,
                shown,
                size: start.size,
                over: false,
                kept: Some(kept),
            })),
            ahead: Arc::default(),
            queue,
            credits: Credits::new(QUEUE),
            all: self.runs.clone(),
        });
        let started = Started {
            io: run.clone(),
            fast: Some(FastPort::new(Fast(run.clone()))),
            proc: None,
        };
        lock(&self.runs).insert(key, started.clone());
        let writer = Arc::downgrade(&run);
        tokio::task::spawn_local(async move {
            while let Some(mut request) = queued.recv().await {
                let run = writer.upgrade();
                let shown = run.is_some_and(|run| run.show(&request.input.body));
                if let Some(receipt) = request.receipt.take() {
                    receipt.say(if shown {
                        InputVerdict::Taken
                    } else {
                        InputVerdict::NotTaken
                    });
                }
            }
        });
        Ok(started)
    }
}

const QUEUE: usize = 64;

impl Creator for Echo {
    fn declare(&self) -> Declaration {
        Declaration {
            name: named("toy.echo"),
            version: "1".to_owned(),
            contract: CONTRACT,
            requires: BTreeSet::new(),
            takes_flavors: true,
            flavors: vec![Flavor {
                name: Self::flavor(),
                other_names: Vec::new(),
                title: "Echo".to_owned(),
                opens: true,
                open_need: Need::of(&[Verb::Create]),
                options_schema: None,
                options_format: named(OPTIONS),
                outputs: vec![OutputSpec {
                    name: named(SCREEN),
                    delivery: Delivery::Stream,
                    formats: vec![named(TEXT)],
                    watch: Need::of(&[Verb::Observe]),
                }],
                input: vec![named(TEXT)],
                input_need: Need::of(&[Verb::Input]),
                methods: vec![MethodSpec {
                    name: named("text"),
                    effect: Effect::Read,
                    need: Need::of(&[Verb::Observe]),
                    drives: false,
                    names: None,
                    on_session: false,
                    args_schema: None,
                    result_schema: None,
                    repeat: Repeat::Safe,
                    timeout_ms: 1000,
                }],
                events: Vec::new(),
                size: SizeUnit::Cells,
                uses_ssh_keys: false,
                knows_reader: false,
                facts: Facts {
                    placeable: true,
                    needs_binding: false,
                    can_be_bound_to: true,
                    can_run_again: true,
                    controllable: true,
                    ends_with: EndsWith::Server,
                    holds_server: true,
                    converses: false,
                },
            }],
            methods: Vec::new(),
        }
    }

    /// Everything it has was started by core.
    fn registered(&self, core: CreatorPort) {
        core.list_done();
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        if *start.options.format != *OPTIONS {
            return now(Err(bad_options("not a greeting")));
        }
        let shown = start
            .saved
            .as_ref()
            .unwrap_or(&start.options)
            .bytes
            .to_vec();
        now(self.begin(&start, core, shown, None))
    }

    fn review(
        &self,
        _: &FlavorName,
        saved: &Opaque,
        _: Option<&Opaque>,
    ) -> Result<Review, Refused> {
        if *saved.format != *OPTIONS {
            return Err(Refused::new("not a greeting"));
        }
        Ok(Review {
            options: saved.clone(),
            summary: StartSummary {
                argv: vec!["echo".to_owned()],
                ..StartSummary::default()
            },
            needs_owner: false,
        })
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        let state = serde_json::from_slice::<Value>(&resume.carried.state.bytes);
        let state = state.unwrap_or_default();
        let seq = state["seq"].as_u64();
        let shown = state["shown"].as_str().map(|text| text.as_bytes().to_vec());
        let alive = are_connected(resume.carried.fds);
        let (Some(seq), Some(shown), true) = (seq, shown, alive) else {
            return now(Err(bad_options("what was carried is damaged")));
        };
        now(self.begin(&resume.start, core, shown, Some(seq)))
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        now(Err(no_such_method(&call)))
    }
}

/// Whether both descriptors are the two ends they were before.
fn are_connected(fds: Vec<OwnedFd>) -> bool {
    let mut ends = fds.into_iter().map(UnixStream::from);
    let (Some(mut a), Some(mut b)) = (ends.next(), ends.next()) else {
        return false;
    };
    let mut byte = [0];
    a.write_all(b"!").is_ok() && b.read_exact(&mut byte).is_ok() && byte == *b"!"
}

fn no_such_method(call: &Call) -> CallFailed {
    CallFailed::Refused {
        why: format!("no method {}", call.method),
    }
}

#[derive(Debug)]
struct Run {
    key: RunKey,
    port: BlockPort,
    screen: Arc<Mutex<Screen>>,
    /// Pieces that must be shown before anything is shown directly.
    ahead: Arc<AtomicUsize>,
    queue: mpsc::Sender<Encoded>,
    credits: Credits,
    all: Arc<Mutex<BTreeMap<RunKey, Started>>>,
}

#[derive(Debug)]
struct Screen {
    writer: StreamWriter,
    shown: Vec<u8>,
    size: Option<Size>,
    over: bool,
    /// Something only a descriptor can hold.
    kept: Option<(UnixStream, UnixStream)>,
}

impl Screen {
    fn cut(&self) -> Cut {
        Cut {
            format: named(TEXT),
            size: self.size,
            after: self.writer.seq(),
            leaves_out: false,
            body: self.shown.clone().into(),
        }
    }
}

impl Run {
    /// Show `bytes`, unless the run is over.
    fn show(&self, bytes: &Body) -> bool {
        let mut screen = lock(&self.screen);
        if screen.over {
            return false;
        }
        screen.shown.extend_from_slice(bytes);
        screen.writer.write(bytes.clone());
        if bytes.ends_with(b"\n") {
            self.port.keep(opaque(SAVED, screen.shown.clone()));
        }
        true
    }

    fn end(&self, outcome: Outcome) {
        let mut screen = lock(&self.screen);
        if std::mem::replace(&mut screen.over, true) {
            return;
        }
        drop(screen);
        lock(&self.all).remove(&self.key);
        self.port.ended(outcome);
    }
}

impl BlockIo for Run {
    fn input(&self, input: Input) -> Option<InputVerdict> {
        Some(if self.show(&input.body) {
            InputVerdict::Taken
        } else {
            InputVerdict::NotTaken
        })
    }

    fn resize(&self, size: Size) -> Result<(), Refused> {
        if size.unit != SizeUnit::Cells || size.width == 0 || size.height == 0 {
            return Err(Refused::new("not a size in cells"));
        }
        let mut screen = lock(&self.screen);
        screen.size = Some(size);
        screen.writer.cut(CutWhy::Resized, screen.cut());
        drop(screen);
        Ok(())
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        if call.method != *"text" {
            return now(Err(no_such_method(&call)));
        }
        now(Ok(opaque(TEXT, lock(&self.screen).shown.clone())))
    }

    fn answer(&self, _: Answer) -> Local<AnswerVerdict> {
        now(AnswerVerdict::TooLate)
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        let shown = lock(&self.screen).shown.clone();
        now(Ok(Some(opaque(SAVED, shown))))
    }

    fn stop(&self, how: Stop) {
        self.end(match how {
            Stop::Ask { .. } => Outcome::Exited { code: 0 },
            Stop::Now => Outcome::Signaled { signal: 9 },
        });
    }

    fn closed(&self, gone: Gone) {
        self.stop(gone.how);
    }

    fn view(&self, open: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        if !open.formats.contains(&named(TEXT)) {
            return now(Err(ViewFailed::NoFormat));
        }
        let cut = lock(&self.screen).cut();
        now(Ok(ViewStart::Shared { cut, adapt: None }))
    }

    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        let mut screen = lock(&self.screen);
        let kept = screen.kept.as_ref().filter(|_| !screen.over);
        let copies = kept.and_then(|(a, b)| Some((a.try_clone().ok()?, b.try_clone().ok()?)));
        let Some((a, b)) = copies else {
            return now(Err(Refused::new("already carried")));
        };
        // The old process says no more about it.
        screen.over = true;
        let state = json!({
            "seq": screen.writer.seq(),
            "shown": String::from_utf8_lossy(&screen.shown),
        });
        drop(screen);
        let (screen, all, key) = (self.screen.clone(), self.all.clone(), self.key);
        let started = lock(&self.all).remove(&self.key);
        let hold = Hold::new(move || {
            lock(&screen).over = false;
            lock(&all).extend(started.map(|started| (key, started)));
        });
        now(Ok(Some(Carried {
            state: opaque(CARRIED, state.to_string()),
            fds: vec![a.into(), b.into()],
            hold,
        })))
    }
}

/// The fast way into one run.
#[derive(Debug)]
struct Fast(Arc<Run>);

fn is_plain(body: &Body) -> bool {
    matches!(body.as_ref(), [b' '..=b'~'])
}

impl FastInput for Fast {
    fn classify(&self, input: &Input) -> InputClass {
        InputClass {
            act: InputAct::Typed,
            line: if input.body.ends_with(b"\n") {
                TypedLine::Closes
            } else {
                TypedLine::Opens
            },
        }
    }

    fn try_inline(&self, input: &Input) -> (InputClass, Inline) {
        let clear = self.0.ahead.load(Ordering::Acquire) == 0;
        let did = if !clear || !is_plain(&input.body) {
            Inline::Busy
        } else if self.0.show(&input.body) {
            Inline::Wrote
        } else {
            Inline::Handled(InputVerdict::NotTaken)
        };
        (self.classify(input), did)
    }

    fn arm_lane(&self) -> Option<LaneGuard> {
        self.0.ahead.fetch_add(1, Ordering::AcqRel);
        Some(LaneGuard::new(Ahead(self.0.ahead.clone())))
    }

    fn encoder(&self) -> Result<Box<dyn InputEncoder>, InputError> {
        Ok(Box::new(Encoder(self.0.clone())))
    }

    fn credits(&self) -> Credits {
        self.0.credits.clone()
    }

    fn submit(&self, request: Encoded) -> Result<(), NotQueued> {
        self.0.queue.try_send(request).map_err(|error| match error {
            mpsc::error::TrySendError::Full(request) => NotQueued::Full(request),
            mpsc::error::TrySendError::Closed(request) => NotQueued::Closed(request),
        })
    }
}

#[derive(Debug)]
struct Ahead(Arc<AtomicUsize>);

impl Drop for Ahead {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Debug)]
struct Encoder(Arc<Run>);

impl InputEncoder for Encoder {
    fn is_closed(&self) -> bool {
        lock(&self.0.screen).over
    }

    fn prepare(&mut self, input: &Input) -> Result<Option<Prepared>, InputError> {
        Ok(Some(Prepared {
            body: input.body.clone(),
            echoes: true,
        }))
    }

    fn prepare_batch(
        &mut self,
        inputs: &[Input],
        max_bytes: usize,
    ) -> Result<Prepared, InputError> {
        let bodies: Vec<_> = inputs.iter().map(|input| &input.body[..]).collect();
        let body = bodies.concat();
        if body.len() > max_bytes {
            return Err(InputError::TooLarge);
        }
        Ok(Prepared {
            body: body.into(),
            echoes: true,
        })
    }
}
