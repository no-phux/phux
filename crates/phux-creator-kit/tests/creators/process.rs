//! The stand-in as a real program, killed in the middle of things.

use std::cell::RefCell;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use phux_core::block::{CreatorName, RunState};
use phux_creator_kit::conformance::{Clock, check};
use phux_creator_kit::{
    Form, Host, Link, Samples, StandInSubject, Subject, Use, link, owner, tell,
};
use phux_resource::creator::{AnswerVerdict, CallFailed, Reply, TELL};

use super::support::{acme, block, listed, said};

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
    fn start(state: &Path) -> (Self, Link) {
        let mut child = Command::new(program())
            .arg(state)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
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
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

/// The program, described to the checks. Connecting again kills the last one.
struct Killed {
    dir: tempfile::TempDir,
    running: RefCell<Option<Program>>,
}

impl Subject for Killed {
    fn creator(&self) -> CreatorName {
        acme()
    }

    fn form(&self) -> Form {
        Form::Outside
    }

    fn connect(&self) -> Link {
        drop(self.running.take());
        let (program, end) = Program::start(&self.dir.path().join("campfire.json"));
        self.running.replace(Some(program));
        end
    }

    fn samples(&self) -> Samples {
        StandInSubject::default().samples()
    }
}

/// The same checks, in real time, across a real process boundary.
#[test]
fn a_real_program_passes_the_same_checks() {
    let verdict = check(Clock::Real, || Killed {
        dir: tempfile::tempdir().unwrap(),
        running: RefCell::new(None),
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
    tokio::task::LocalSet::new().block_on(&runtime, async {
        let host = Host::new();
        let (program, end) = Program::start(&state);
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

        let (_program, end) = Program::start(&state);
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
    });
}
