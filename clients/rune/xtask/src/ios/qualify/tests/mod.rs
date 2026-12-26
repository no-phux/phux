//! Qualification driver tests: behavioural ports of the Python suites
//! (`clients/rune/scripts/test_ios_*.py`), against a scripted simulator.

mod capture;
mod discovery;
mod flow;
mod lane;
mod limits;
mod opencode_failure;
mod opencode_launch;
mod reader;
mod reports;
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

use super::lane::{Clock, Host, Lane, MARKER, Stalled};
use super::reports::{INPUT_CONTRACTS, SESSION};

pub(super) const UDID: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
pub(super) const KEY: &str = "11111111-1111-4111-8111-111111111111";
pub(super) const CHALLENGE: &str = "AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE";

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

/// A clock tests drive: `sleep` advances monotonic `now`; `wall` is host UTC
/// epoch milliseconds, step-able independently of the monotonic deadline.
pub(super) struct Manual {
    pub now: Rc<Cell<f64>>,
    pub wall: Rc<Cell<i64>>,
}

impl Clock for Manual {
    fn now(&self) -> f64 {
        self.now.get()
    }

    fn sleep(&self, seconds: f64) {
        self.now.set(self.now.get() + seconds);
    }

    fn wall_unix_ms(&self) -> i64 {
        self.wall.get()
    }
}

/// A deterministic host wall clock for evidence timestamps.
pub(super) const WALL_UNIX_MS: i64 = 1_797_000_000_000;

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
        Self::new_with_wall(respond, &Rc::new(Cell::new(WALL_UNIX_MS)))
    }

    /// As [`Self::new`], with a host wall clock tests can step.
    pub(super) fn new_with_wall<F>(respond: impl FnOnce(PathBuf) -> F, wall: &Rc<Cell<i64>>) -> Self
    where
        F: FnMut(&[String]) -> Reply + 'static,
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["out", "scratch", "documents"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        let (app, phux) = (root.join("Phux Rune.app"), root.join("phux"));
        let scratch = root.join("scratch");
        let mut lane = Lane::new(&app, &phux, &root.join("out"), &scratch, "quic");
        let (calls, now) = (Calls::default(), Rc::new(Cell::new(0.0)));
        lane.host = host(
            respond(root.join("documents")),
            calls.clone(),
            now.clone(),
            wall.clone(),
        );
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
    wall: Rc<Cell<i64>>,
) -> Host {
    let clock = Box::new(Manual {
        now: now.clone(),
        wall,
    });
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
        "/Users/x/Library/Developer/CoreSimulator/Devices/{}/data/Rune.app/Rune",
        UDID.to_uppercase()
    );
    (argv[0] == "/bin/ps").then_some(Reply::Out(path))
}

/// A cooperative app in `documents`: alive, screenshots, sealing,
/// background/foreground receipts, and the glass probe.
pub(super) fn app(documents: PathBuf) -> impl FnMut(&[String]) -> Reply {
    move |argv| {
        if let Some(reply) = alive(argv) {
            return reply;
        }
        let call: Vec<&str> = argv.iter().map(String::as_str).collect();
        match call.as_slice() {
            ["simctl", "io", _, "screenshot", path] => fs::write(path, b"png").unwrap(),
            ["simctl", "launch", _, "com.apple.springboard"] => background(&documents),
            ["simctl", "launch", _, bundle, ..] if *bundle == super::BUNDLE_ID => {
                foreground(&documents);
            }
            ["simctl", "spawn", _, "notifyutil", "-p", signal] => {
                if *signal == super::reader::READER_SIGNAL {
                    write(&documents.join("rune-reader.json"), &reader::receipt());
                } else {
                    write(&documents.join("rune-glass.json"), &scene::glass());
                }
            }
            _ => {}
        }
        ok()
    }
}

fn background(documents: &Path) {
    for prefix in ["", "resume-"] {
        let stem = documents.join(format!("{prefix}rune-connection-diagnostics"));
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
    let receipt = json!({"schema": 1, "background_frames": 3, "foreground_marker": CHALLENGE});
    write(&documents.join("rune-background.json"), &receipt);
}

fn foreground(documents: &Path) {
    let input = json!({"schema": 1, "foreground_marker": CHALLENGE, "input_through_native": true});
    write(&documents.join("rune-foreground.json"), &input);
    write(&documents.join("rune-lifecycle.json"), &lifecycle());
}

pub(super) fn lifecycle() -> Value {
    json!({"schema": 1, "background_frames": 3, "resumed_frames": 4, "marker_seen": true,
        "foreground_marker": CHALLENGE})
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

pub(super) fn valid_report() -> Value {
    json!({
        "schema": 1, "protocol": 1, "session": SESSION, "frames": 3, "terminal_id": "123", "connected": true,
        "input_through_native": true, "input_ready": true, "input_refusals": 0,
        "composer_through_native": true, "composer": {"draft_empty": true, "pending": false},
        "marker_seen": true, "transport": "paired-quic", "input_contracts": INPUT_CONTRACTS,
        "onboarding_import": true, "onboarding_confirmed": true, "resumed_identity": false,
        "surface_at_scale": true, "key_id": KEY,
    })
}

/// The report and tree one process publishes for `marker`.
pub(super) fn paired_evidence(marker: &str) -> (Value, Value) {
    let mut report = valid_report();
    report["tree_marker_seen"] = true.into();
    report["tree_frames"] = 3.into();
    let mut labels = vec![json!({"role": "label", "name": format!("[[{marker}]]")})];
    if marker == MARKER {
        labels.push(json!({"role": "label", "name": "[[RUNE_IOS_COMPOSER_OK]]"}));
    } else {
        let fields = report.as_object_mut().unwrap();
        fields.remove("composer_through_native");
        fields.remove("composer");
        for (key, value) in [
            ("onboarding_import", false),
            ("onboarding_confirmed", false),
        ] {
            fields.insert(key.into(), value.into());
        }
        fields.insert("resumed_identity".into(), true.into());
    }
    let tree = json!({
        "role": "window",
        "qualification": {"schema": 1, "marker": marker, "frames": 3, "terminal_id": "123"},
        "children": [
            {"role": "label", "name": SESSION},
            {"role": "generic", "key": "grid-123", "children": labels},
        ],
    });
    (tree, report)
}

/// Publish one process's report and tree into `documents`.
pub(super) fn publish(documents: &Path, marker: &str) {
    let (tree, report) = paired_evidence(marker);
    write(&documents.join("rune-qualification.json"), &report);
    write(&documents.join("rune-tree.json"), &tree);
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

/// A clean trace: one usable attempt, then (with `input`) ready and injected.
pub(super) fn trace(input: bool) -> String {
    let mut phases = vec![
        "attempt_started",
        "dial_started",
        "dial_connected",
        "hello_sent",
        "hello_received",
        "hello_accepted",
        "topology_received",
        "topology_applied",
    ];
    if input {
        phases.extend(["input_ready", "input_injected", "input_injected"]);
    }
    let rows = (0..)
        .zip(phases)
        .map(|(at, phase)| row(1, 1, at, at, phase) + "\n");
    rows.collect()
}
