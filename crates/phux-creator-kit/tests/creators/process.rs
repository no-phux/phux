//! The stand-in as a real program, killed in the middle of things.

use std::cell::RefCell;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use phux_core::block::{CreatorName, RunState};
use phux_creator_kit::conformance::{Clock, check};
use phux_creator_kit::stand_in::Timer;
use phux_creator_kit::{
    Form, Host, Link, Samples, StandInSubject, Subject, TimerSubject, Use, link, owner, tell,
};
use phux_resource::creator::{AnswerVerdict, CallFailed, Reply, TELL};

use super::support::{LONGEST, acme, block, listed, said};

/// Where the stand-in was built, as `cargo test` or nextest says at run time.
fn program() -> std::ffi::OsString {
    let mut names = [
        "CARGO_BIN_EXE_phux-creator-stand-in",
        "NEXTEST_BIN_EXE_phux-creator-stand-in",
    ]
    .into_iter();
    names.find_map(std::env::var_os).expect("a test driver")
}

/// The program, and core's end of a connection to it.
struct Program(Child);

impl Program {
    fn start(which: &str, state: &Path) -> (Self, Link) {
        let mut child = Command::new(program())
            .arg(which)
            .arg(state)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (ours, theirs) = link();
        let mut input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let Link { send, mut recv } = ours;
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if send.blocking_send(line).is_err() {
                    return;
                }
            }
        });
        std::thread::spawn(move || {
            while let Some(line) = recv.blocking_recv() {
                if writeln!(input, "{line}").is_err() {
                    return;
                }
            }
        });
        (Self(child), theirs)
    }
}

impl Drop for Program {
    /// SIGKILL: it can't say goodbye, or save anything more.
    fn drop(&mut self) {
        // It may have ended by itself.
        drop(self.0.kill());
        self.0.wait().unwrap();
    }
}

/// A program, described to the checks. Connecting again kills the last one.
struct Killed {
    which: &'static str,
    name: CreatorName,
    samples: Samples,
    dir: tempfile::TempDir,
    running: RefCell<Option<Program>>,
}

impl Killed {
    fn new(which: &'static str, like: &impl Subject) -> Self {
        Self {
            which,
            name: like.creator(),
            samples: like.samples(),
            dir: tempfile::tempdir().unwrap(),
            running: RefCell::new(None),
        }
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state.json")
    }
}

impl Subject for Killed {
    fn creator(&self) -> CreatorName {
        self.name.clone()
    }

    fn form(&self) -> Form {
        Form::Outside
    }

    fn connect(&self) -> Link {
        drop(self.running.take());
        let (program, end) = Program::start(self.which, &self.state());
        self.running.replace(Some(program));
        end
    }

    /// It writes down what it starts before it starts it.
    fn began(&self) -> Option<usize> {
        let saved = std::fs::read_to_string(self.state()).unwrap_or_default();
        (self.which == "timer").then(|| Timer::load(&saved).began())
    }

    /// One that gave up has ended, and nothing starts it again.
    fn redials(&self) -> Option<bool> {
        let mut running = self.running.borrow_mut();
        let ended = running.as_mut()?.0.try_wait().unwrap();
        Some(ended.is_none())
    }

    fn samples(&self) -> Samples {
        self.samples.clone()
    }
}

/// The same checks, in real time, across a real process boundary. Going
/// private needs someone at Acme, whom nobody can play from here.
#[test]
fn real_programs_pass_the_same_checks() {
    let verdict = check(Clock::Real, || {
        Killed::new("campfire", &StandInSubject::default())
    });
    assert_eq!(verdict.failures(), Vec::<String>::new(), "{verdict}");
    assert_eq!(verdict.skipped().len(), 12, "{verdict}");
    let verdict = check(Clock::Real, || {
        Killed::new("timer", &TimerSubject::default())
    });
    assert_eq!(verdict.failures(), Vec::<String>::new(), "{verdict}");
    assert_eq!(verdict.skipped().len(), 9, "{verdict}");
}

#[test]
fn a_killed_program_comes_back_to_its_blocks_and_repeats_nothing() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("campfire.json");
    let test = async {
        let host = Host::new();
        let (program, end) = Program::start("campfire", &state);
        let _first = host.connect(&acme(), end);
        listed(&host).await;
        let plan = block(&host, "c-1");
        let run = host.run(plan).unwrap();
        host.place(plan).unwrap();
        let place = host.model().place(plan);
        let used = |words: &str| Use {
            method: TELL.parse().unwrap(),
            args: tell(words),
            from: owner(),
        };
        let operation = host.operation();
        let asked = used("ask: Friday or Monday?");
        let told = host.call(plan, asked.clone(), operation).await.unwrap();
        let ask = host
            .until("it asked", |host| host.asks(plan).into_iter().next())
            .await
            .unwrap();
        let log = said(&host, plan);

        // Its proof is in there: whoever reads it can take its place.
        let mode = std::fs::metadata(&state).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        drop(program);
        host.until("the connection ended", |host| {
            (!host.is_up(&acme())).then_some(())
        })
        .await
        .unwrap();
        assert_eq!(
            host.run(plan).unwrap(),
            run,
            "a dropped connection ends nothing"
        );
        let gone = host.call(plan, used("hello?"), host.operation()).await;
        assert!(matches!(gone, Err(CallFailed::Refused { .. })), "{gone:?}");

        let (_program, end) = Program::start("campfire", &state);
        let _second = host.connect(&acme(), end);
        listed(&host).await;
        assert_eq!(block(&host, "c-1"), plan);
        assert_eq!(host.model().place(plan), place);
        let back = host.run(plan).unwrap();
        assert_eq!((back.id, back.state), (run.id, RunState::Running));
        assert!(back.generation > run.generation);
        assert_eq!(said(&host, plan), log, "nothing was said twice");
        assert_eq!(host.asks(plan), std::slice::from_ref(&ask));
        // Core did not know whether its call arrived, so it asks again.
        assert_eq!(host.call(plan, asked, operation).await.unwrap(), told);
        host.settle().await;
        assert_eq!(said(&host, plan), log, "and it was not done twice");
        let reply = Reply::Choice {
            chosen: ["monday".to_owned()].into(),
            custom: None,
        };
        let answer = host.reply_to(&ask, reply, owner());
        assert_eq!(host.answer(plan, answer).await, AnswerVerdict::Taken);
        assert_eq!(host.faults(), Vec::<String>::new());
    };
    let waited = tokio::task::LocalSet::new().block_on(&runtime, async {
        tokio::time::timeout(LONGEST, test).await
    });
    waited.expect("it waits for something that never comes");
}
