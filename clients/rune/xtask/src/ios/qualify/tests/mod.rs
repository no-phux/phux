//! Qualification driver tests: behavioural ports of the Python suites
//! (`clients/rune/scripts/test_ios_*.py`), against a scripted simulator.

mod capture;
mod discovery;
mod lane;
mod limits;
mod scene;
mod simulator;
mod supervise;
mod trace;

use std::cell::{Cell, RefCell};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Value, json};

use super::lane::{Clock, Host, Lane, Stalled};
use super::reports::{INPUT_CONTRACTS, SESSION};

pub(super) const UDID: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
pub(super) const KEY: &str = "11111111-1111-4111-8111-111111111111";

/// What a scripted command does.
pub(super) enum Reply {
    Out(String),
    Fail,
    Stall,
}

pub(super) fn ok() -> Reply {
    Reply::Out(String::new())
}

pub(super) type Calls = Rc<RefCell<Vec<Vec<String>>>>;
pub(super) type App = dyn FnMut(&[String]) -> Reply;

/// A clock tests drive: `sleep` advances monotonic `now`.
pub(super) struct Manual {
    pub now: Rc<Cell<f64>>,
}

impl Clock for Manual {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn sleep(&self, seconds: f64) {
        self.now.set(self.now.get() + seconds);
    }
}

/// A lane over `root/out` whose commands `respond` answers; every argv is
/// recorded (`xcrun simctl` dropped).
pub(super) struct Fixture {
    pub lane: Lane,
    pub calls: Calls,
    pub now: Rc<Cell<f64>>,
    pub root: PathBuf,
    _dir: tempfile::TempDir,
}

impl Fixture {
    /// A lane whose commands `respond(documents)` answers.
    pub(super) fn new<F>(respond: impl FnOnce(PathBuf) -> F) -> Self
    where
        F: FnMut(&[String]) -> Reply + 'static,
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["out", "scratch", "documents"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        let (app, phux) = (root.join("Phux.app"), root.join("phux"));
        let scratch = root.join("scratch");
        let mut lane = Lane::new(&app, &phux, &root.join("out"), &scratch, "quic");
        let (calls, now) = (Calls::default(), Rc::new(Cell::new(0.0)));
        lane.host = host(respond(root.join("documents")), calls.clone(), now.clone());
        Self {
            lane,
            calls,
            now,
            root,
            _dir: dir,
        }
    }

    /// As launched: an owned simulator, its documents, and an app process.
    pub(super) fn launched(respond: impl FnMut(&[String]) -> Reply + 'static) -> Self {
        Self::new(|_| respond).launch()
    }

    /// Launched, with the cooperative [`app`] behind `wrap`.
    pub(super) fn cooperative(
        mut wrap: impl FnMut(&[String], &mut App) -> Reply + 'static,
    ) -> Self {
        let fixture = Self::new(|documents| {
            let mut inner: Box<App> = Box::new(app(documents));
            move |argv: &[String]| wrap(argv, &mut inner)
        });
        fixture.launch()
    }

    pub(super) fn launch(mut self) -> Self {
        self.lane.udid = Some(UDID.to_owned());
        self.lane.documents = Some(self.documents());
        self.lane.diagnostic_prefixes.push("");
        self.lane.diagnostic_pid = Some(42);
        self
    }

    pub(super) fn documents(&self) -> PathBuf {
        self.root.join("documents")
    }

    pub(super) fn out(&self, name: &str) -> PathBuf {
        self.lane.out.join(name)
    }

    /// The recorded simctl subcommands, e.g. `["launch", UDID, ...]`.
    pub(super) fn simctl(&self) -> Vec<Vec<String>> {
        let calls = self.calls.borrow();
        let simctl = calls
            .iter()
            .filter(|argv| argv.first().is_some_and(|a| a == "simctl"));
        simctl.map(|argv| argv[1..].to_vec()).collect()
    }

    pub(super) fn verbs(&self) -> Vec<String> {
        self.simctl()
            .into_iter()
            .map(|argv| argv[0].clone())
            .collect()
    }
}

fn host(
    mut respond: impl FnMut(&[String]) -> Reply + 'static,
    calls: Calls,
    now: Rc<Cell<f64>>,
) -> Host {
    let clock = Box::new(Manual { now: now.clone() });
    let exec = move |argv: &[String], _: &_, secs: u64, mut out: fs::File, _| {
        let argv = match argv {
            [xcrun, rest @ ..] if xcrun == "/usr/bin/xcrun" => rest.to_vec(),
            _ => argv.to_vec(),
        };
        calls.borrow_mut().push(argv.clone());
        match respond(&argv) {
            Reply::Out(text) => out
                .write_all(text.as_bytes())
                .map(|()| true)
                .map_err(Into::into),
            Reply::Fail => Ok(false),
            Reply::Stall => {
                now.set(now.get() + secs as f64);
                Err(Stalled(format!("`{}` stalled past {secs}s", argv.join(" "))).into())
            }
        }
    };
    Host {
        exec: Box::new(exec),
        clock,
    }
}

/// The simulator app's host process path, as `ps -o comm=` reports it.
pub(super) fn alive(argv: &[String]) -> Option<Reply> {
    let path = format!(
        "/Users/x/Library/Developer/CoreSimulator/Devices/{}/data/Phux.app/Phux",
        UDID.to_uppercase()
    );
    (argv[0] == "/bin/ps").then_some(Reply::Out(path))
}

/// A cooperative app in `documents`: alive, screenshots and sealing.
pub(super) fn app(documents: PathBuf) -> impl FnMut(&[String]) -> Reply {
    move |argv| {
        if let Some(reply) = alive(argv) {
            return reply;
        }
        let call: Vec<&str> = argv.iter().map(String::as_str).collect();
        match call.as_slice() {
            ["simctl", "io", _, "screenshot", path] => fs::write(path, b"png").unwrap(),
            ["simctl", "launch", _, "com.apple.springboard"] => background(&documents),
            _ => {}
        }
        ok()
    }
}

fn background(documents: &Path) {
    for prefix in ["", "resume-"] {
        let stem = documents.join(format!("{prefix}blood-connection-diagnostics"));
        let status = stem.with_extension("status.json");
        if stem.with_extension("finish").exists() && !status.exists() {
            let trace = fs::read(stem.with_extension("jsonl")).unwrap_or_default();
            let events = String::from_utf8_lossy(&trace).lines().count();
            write(
                &status,
                &json!({"complete": true, "failed": false, "events": events}),
            );
        }
    }
    let receipt = json!({"schema": 1, "sealed":true});
    write(&documents.join("blood-background.json"), &receipt);
}

pub(super) fn write(path: &Path, value: &Value) {
    fs::write(path, value.to_string()).unwrap();
}

pub(super) fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

pub(super) fn error<T: std::fmt::Debug>(result: anyhow::Result<T>) -> String {
    format!("{:#}", result.unwrap_err())
}

pub(super) fn row(
    connection: u64,
    attempt: u64,
    elapsed: u64,
    process: u64,
    phase: &str,
) -> String {
    json!({"connection": connection, "attempt": attempt, "elapsed_ms": elapsed,
        "process_elapsed_ms": process, "phase": phase})
    .to_string()
}

pub(super) fn valid_report() -> Value {
    json!({"schema":1, "session":SESSION, "pid":42, "key_id":KEY, "transport":"quic",
        "resumed_identity":false, "input_contracts":INPUT_CONTRACTS,
        "proof":{"marker":"B1234ABCD","older":"178"}})
}

/// A successful dial, optionally preceded by a separate enrollment.
pub(super) fn trace(enroll: bool) -> String {
    let mut phases = vec![
        "attempt_started",
        "dial_started",
        "dial_plan_started",
        "dial_plan_ready",
        "over_quic",
        "tls_sign_started",
        "tls_sign_returned",
        "dial_connected",
    ];
    if enroll {
        phases.splice(
            ..0,
            ["attempt_started", "enroll_runtime", "enroll_succeeded"],
        );
    }
    let rows = (0..)
        .zip(phases)
        .map(|(at, phase)| row(if enroll && at < 3 { 2 } else { 1 }, 1, at, at, phase) + "\n");
    rows.collect()
}
