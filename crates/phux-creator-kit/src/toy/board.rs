//! A creator with a picture, a log and questions, and nothing to type into.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use phux_core::Stamp;
use phux_core::block::{EndsWith, Facts, FlavorName, Opaque, Outcome};
use phux_protocol::kinds::Verb;
use phux_resource::creator::{
    Activity, Announce, Answer, AnswerBy, AnswerVerdict, Ask, AskForm, BlockIo, BlockPort,
    CONTRACT, Call, CallFailed, Carried, Creator, CreatorPort, Declaration, Delivery, Effect,
    EventSpec, Flavor, Gone, Hold, Input, InputVerdict, Local, MethodSpec, Need, NewRecord,
    NewSnapshot, OpenView, OutputSpec, Refused, Repeat, Reply, Resume, Review, Role, Size,
    SizeUnit, Start, StartFailed, StartSummary, Started, Status, Stop, Undeclared, ViewFailed,
    ViewStart, Withdrawn,
};

use serde_json::{Value, json};

use super::{Answers, RunKey, bad_options, lock, named, now, opaque};

const OPTIONS: &str = "toy.board/1";
const PIXELS: &str = "pixels";
const EVENTS: &str = "events";
const BITMAP: &str = "toy.bitmap/1";
const STROKE: &str = "toy.stroke/1";
const CARRIED: &str = "toy.board-carried/1";

/// The creator `toy.board`. It announces one board, the wall, that was
/// there before phux was.
#[derive(Debug)]
pub struct Board {
    runs: Arc<Mutex<BTreeMap<RunKey, Started>>>,
    wall: Arc<Sheet>,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            runs: Arc::default(),
            wall: Sheet::new(b"wall".to_vec()),
        }
    }
}

impl Board {
    /// Its flavor.
    #[must_use]
    pub fn flavor() -> FlavorName {
        named("sheet")
    }

    /// Options for a sheet that starts as `picture`.
    #[must_use]
    pub fn options(picture: &str) -> Opaque {
        opaque(OPTIONS, picture.to_owned())
    }

    /// Arguments that draw `stroke`. A `?` makes it ask first.
    #[must_use]
    pub fn stroke(stroke: &str) -> Opaque {
        opaque(STROKE, stroke.to_owned())
    }

    fn begin(&self, start: &Start, port: BlockPort, sheet: Arc<Sheet>) -> Started {
        let key = (start.block.block, start.run);
        let mut runs = lock(&self.runs);
        if let Some(started) = runs.get(&key) {
            return started.clone();
        }
        sheet.attach(port);
        let started = Started {
            io: Arc::new(Run {
                sheet,
                over: self.runs.clone(),
                key,
            }),
            fast: None,
            proc: None,
        };
        runs.insert(key, started.clone());
        started
    }
}

fn method(name: &str, effect: Effect) -> MethodSpec {
    let reads = effect == Effect::Read;
    MethodSpec {
        name: named(name),
        effect,
        need: Need::of(if reads {
            &[Verb::Observe]
        } else {
            &[Verb::Input]
        }),
        drives: !reads,
        names: None,
        on_session: false,
        args_schema: None,
        result_schema: None,
        repeat: if reads { Repeat::Safe } else { Repeat::Once },
        timeout_ms: 1000,
    }
}

impl Creator for Board {
    fn declare(&self) -> Declaration {
        let output = |name: &str, delivery, format: &str| OutputSpec {
            name: named(name),
            delivery,
            formats: vec![named(format)],
            watch: Need::of(&[Verb::Observe]),
        };
        Declaration {
            name: named("toy.board"),
            version: "1".to_owned(),
            contract: CONTRACT,
            requires: BTreeSet::new(),
            takes_flavors: true,
            flavors: vec![Flavor {
                name: Self::flavor(),
                other_names: vec![named("canvas")],
                title: "Board".to_owned(),
                opens: true,
                open_need: Need::of(&[Verb::Create]),
                options_schema: Some(r#"{"type":"string"}"#.to_owned()),
                options_format: named(OPTIONS),
                outputs: vec![
                    output(PIXELS, Delivery::Snapshot, BITMAP),
                    output(EVENTS, Delivery::Log, STROKE),
                ],
                input: Vec::new(),
                input_need: Need::of(&[Verb::Input]),
                methods: vec![method("draw", Effect::Write), method("look", Effect::Read)],
                events: vec![EventSpec {
                    name: named("drawn"),
                    need: Need::of(&[Verb::Observe]),
                    schema: None,
                }],
                size: SizeUnit::Pixels,
                uses_ssh_keys: false,
                knows_reader: false,
                facts: Facts {
                    controllable: true,
                    converses: true,
                    ends_with: EndsWith::Itself,
                    ..Facts::UNSEEN
                },
            }],
            methods: vec![method("count", Effect::Read)],
        }
    }

    fn registered(&self, core: CreatorPort) {
        let wall = self.wall.clone();
        let announce = Announce {
            external: named("wall"),
            flavor: Self::flavor(),
            name: Some("The wall".to_owned()),
            session: None,
            bound_to: None,
            runs_in: None,
            started_by: None,
            acts_for: Some(Role::Shared),
            reach: None,
            status: None,
            clear: BTreeSet::new(),
            again: None,
        };
        let io = Arc::new(Announced(wall.clone(), core.clone()));
        let answer = core.announce(announce, io);
        tokio::task::spawn_local(async move {
            if let Ok((_, Some(port))) = answer.await {
                wall.attach(port);
            }
            core.list_done();
        });
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        if *start.options.format != *OPTIONS {
            return now(Err(bad_options("not a picture")));
        }
        let picture = start.saved.clone().unwrap_or_else(|| start.options.clone());
        now(Ok(self.begin(
            &start,
            core,
            Sheet::new(picture.bytes.to_vec()),
        )))
    }

    fn review(
        &self,
        _: &FlavorName,
        saved: &Opaque,
        _: Option<&Opaque>,
    ) -> Result<Review, Refused> {
        if *saved.format != *OPTIONS {
            return Err(Refused::new("not a picture"));
        }
        Ok(Review {
            options: saved.clone(),
            summary: StartSummary::default(),
            needs_owner: false,
        })
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        let Some(sheet) = Sheet::from_carried(&resume.carried.state) else {
            return now(Err(bad_options("what was carried is damaged")));
        };
        now(Ok(self.begin(&resume.start, core, Arc::new(sheet))))
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        if call.method != *"count" {
            return now(Err(refused("no such method")));
        }
        let count = lock(&self.runs).len() + 1;
        now(Ok(opaque("text/plain", count.to_string())))
    }
}

fn refused(why: &str) -> CallFailed {
    CallFailed::Refused {
        why: why.to_owned(),
    }
}

/// One board. It goes on whether or not phux shows it.
#[derive(Debug)]
struct Sheet(Mutex<Drawn>);

#[derive(Debug)]
struct Drawn {
    port: Option<BlockPort>,
    picture: Vec<u8>,
    strokes: u64,
    ask: Option<Ask>,
    calls: Answers<Result<Opaque, CallFailed>>,
    answers: Answers<AnswerVerdict>,
}

impl Sheet {
    fn new(picture: Vec<u8>) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Drawn {
            port: None,
            picture,
            strokes: 0,
            ask: None,
            calls: Answers::default(),
            answers: Answers::default(),
        })))
    }

    /// What another server process must know to go on.
    fn to_carried(&self) -> Opaque {
        let drawn = lock(&self.0);
        let state = json!({
            "picture": drawn.picture, "strokes": drawn.strokes, "ask": drawn.ask,
        });
        drop(drawn);
        opaque(CARRIED, state.to_string())
    }

    fn from_carried(state: &Opaque) -> Option<Self> {
        let state: Value = serde_json::from_slice(&state.bytes).ok()?;
        let part = |name: &str| state[name].clone();
        Some(Self(Mutex::new(Drawn {
            port: None,
            picture: serde_json::from_value(part("picture")).ok()?,
            strokes: serde_json::from_value(part("strokes")).ok()?,
            ask: serde_json::from_value(part("ask")).ok()?,
            calls: Answers::default(),
            answers: Answers::default(),
        })))
    }

    /// Show it through `port` from now on, with whatever it is asking.
    fn attach(&self, port: BlockPort) {
        let mut drawn = lock(&self.0);
        if let Some(ask) = &drawn.ask {
            port.ask(ask.clone());
        }
        drawn.port = Some(port);
        drop(drawn.show());
    }

    fn detach(&self) -> Option<BlockPort> {
        lock(&self.0).port.take()
    }

    fn call(&self, call: &Call) -> Result<Opaque, CallFailed> {
        let mut drawn = lock(&self.0);
        match (call.method.as_str(), call.operation) {
            ("look", _) => Ok(opaque(BITMAP, drawn.picture.clone())),
            ("draw", Some(operation)) => {
                let mut calls = std::mem::take(&mut drawn.calls);
                let result = calls.first(operation, || drawn.draw(&call.args));
                drawn.calls = calls;
                result
            }
            _ => Err(refused("no such method")),
        }
    }

    fn answer(&self, answer: &Answer) -> AnswerVerdict {
        let mut drawn = lock(&self.0);
        let mut answers = std::mem::take(&mut drawn.answers);
        let verdict = answers.first(answer.operation, || drawn.answered(answer));
        drawn.answers = answers;
        verdict
    }
}

impl Drawn {
    fn show(&self) -> Result<(), Undeclared> {
        let Some(port) = &self.port else {
            return Ok(());
        };
        port.snapshot(PIXELS)?.set(NewSnapshot {
            format: named(BITMAP),
            size: None,
            body: self.picture.clone().into(),
        });
        Ok(())
    }

    fn draw(&mut self, stroke: &Opaque) -> Result<Opaque, CallFailed> {
        if *stroke.format != *STROKE {
            return Err(refused("not a stroke"));
        }
        self.strokes += 1;
        self.picture.extend_from_slice(&stroke.bytes);
        let undeclared = |error: Undeclared| CallFailed::Failed {
            why: error.to_string(),
        };
        self.show().map_err(undeclared)?;
        if let Some(port) = &self.port {
            port.log(EVENTS).map_err(undeclared)?.add(NewRecord {
                kind: named("stroke"),
                at: None,
                source_seq: Some(self.strokes),
                by: None,
                withheld: false,
                body: stroke.bytes.clone().into(),
            });
            port.event(named("drawn"), stroke.clone());
        }
        if stroke.bytes.contains(&b'?') {
            self.ask();
        }
        Ok(opaque("text/plain", self.strokes.to_string()))
    }

    fn ask(&mut self) {
        let ask = Ask {
            id: named(&format!("stroke-{}", self.strokes)),
            revision: 1,
            title: "Keep it?".to_owned(),
            body: None,
            form: AskForm::Confirm.into(),
            open_in: None,
            answerable: true,
            answer_by: AnswerBy::Person,
            until: None,
            exact: true,
        };
        if let Some(port) = &self.port {
            port.ask(ask.clone());
            port.status(Status {
                activity: Activity::NeedsYou,
                ..Status::default()
            });
        }
        self.ask = Some(ask);
    }

    fn answered(&mut self, answer: &Answer) -> AnswerVerdict {
        let Some(ask) = &self.ask else {
            return AnswerVerdict::TooLate;
        };
        if answer.ask != ask.id {
            return AnswerVerdict::TooLate;
        }
        if let Err(refused) = ask.accepts(answer, Stamp(0)) {
            return AnswerVerdict::Refused { why: refused.why };
        }
        if answer.reply.known() == Some(&Reply::Confirm(false)) {
            self.picture.pop();
        }
        self.ask = None;
        AnswerVerdict::Taken
    }
}

/// The wall, which outlives its block.
#[derive(Debug)]
struct Announced(Arc<Sheet>, CreatorPort);

/// A sheet phux asked for, which ends with its run.
#[derive(Debug)]
struct Run {
    sheet: Arc<Sheet>,
    over: Arc<Mutex<BTreeMap<RunKey, Started>>>,
    key: RunKey,
}

impl Run {
    fn end(&self, outcome: Outcome) {
        lock(&self.over).remove(&self.key);
        if let Some(port) = self.sheet.detach() {
            port.ended(outcome);
        }
    }
}

macro_rules! board_io {
    ($name:ident, $sheet:tt, $($own:item)*) => {
        impl BlockIo for $name {
            fn input(&self, _: Input) -> Option<InputVerdict> {
                Some(InputVerdict::Refused {
                    why: "nothing is typed into a board".to_owned(),
                })
            }

            fn resize(&self, size: Size) -> Result<(), Refused> {
                if size.unit == SizeUnit::Pixels && size.width > 0 && size.height > 0 {
                    return Ok(());
                }
                Err(Refused::new("not a size in pixels"))
            }

            fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
                now(self.$sheet.call(&call))
            }

            fn answer(&self, answer: Answer) -> Local<AnswerVerdict> {
                now(self.$sheet.answer(&answer))
            }

            fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
                let picture = lock(&self.$sheet.0).picture.clone();
                now(Ok(Some(opaque(BITMAP, picture))))
            }

            fn view(&self, _: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
                now(Err(ViewFailed::NoFormat))
            }

            $($own)*
        }
    };
}

board_io! {
    Announced, 0,

    /// Stopping is not for phux to do: others draw on it too.
    fn stop(&self, _: Stop) {}

    /// It was there before phux and goes on.
    fn closed(&self, _: Gone) {
        if let Some(port) = self.0.detach() {
            self.1.withdraw(port.at(), Withdrawn::Archived);
        }
    }
}

board_io! {
    Run, sheet,

    fn stop(&self, _: Stop) {
        self.end(Outcome::Finished { ok: true });
    }

    fn closed(&self, gone: Gone) {
        self.stop(gone.how);
    }

    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        let port = self.sheet.detach();
        let (sheet, over, key) = (self.sheet.clone(), self.over.clone(), self.key);
        let started = lock(&self.over).remove(&self.key);
        let hold = Hold::new(move || {
            if let Some(port) = port {
                sheet.attach(port);
            }
            lock(&over).extend(started.map(|started| (key, started)));
        });
        now(Ok(Some(Carried {
            state: self.sheet.to_carried(),
            fds: Vec::new(),
            hold,
        })))
    }
}
