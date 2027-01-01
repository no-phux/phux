//! That a line is in the audit log before anybody hears of what it says.

use std::error::Error;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal as Tell, kill};
use nix::unistd::Pid;
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::BlockKey;
use phux_core::{OperationId, SessionKey};
use phux_protocol::v2::ToClient;
use phux_protocol::v2::client::{self as ask, Target};
use phux_protocol::v2::terminal::{CLIPBOARD, CLIPBOARD_ARGS, ClipboardArgs, SIGNAL, Signal};
use phux_protocol::v2::{self as wire};
use serde_json::{Value, json};

use crate::cli::phux;
use crate::client::{Client, rand_bytes, same};
use crate::life::{command, made, session};
use crate::page::ends::children;
use crate::server::{SOON, Server, until};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// Less than an answer waits for a writer that hangs.
const A_WHILE: Duration = Duration::from_millis(700);

/// A server in Rust writes the log itself.
fn has_a_writer() -> bool {
    std::env::var_os("PHUX_TEST_SERVER").is_some()
}

/// The process that writes the log.
fn writer(server: &Server) -> Tested<Pid> {
    // For a moment it looks like the server that starts it.
    let pid = until("the writer", || {
        let all = children(server.pid());
        let found = all.iter().find(|(_, says)| says.contains(" --log "));
        found.map(|(pid, _)| *pid)
    });
    Ok(Pid::from_raw(i32::try_from(pid)?))
}

/// Lets the writer go on once it was still for [`A_WHILE`], or at once when told
/// that there is an answer. Says whether it was told so first.
fn wakes(writer: Pid) -> (Sender<()>, JoinHandle<nix::Result<bool>>) {
    let (answered, hears) = channel();
    let wakes = std::thread::spawn(move || {
        let too_early = hears.recv_timeout(A_WHILE).is_ok();
        kill(writer, Tell::SIGCONT).map(|()| too_early)
    });
    (answered, wakes)
}

/// What the file has now. It is read at once, so nothing is waited for.
fn lines(server: &Server) -> Tested<Vec<Value>> {
    let text = std::fs::read_to_string(server.dir().join("audit/audit.jsonl"))?;
    let all = text.lines().map(serde_json::from_str);
    Ok(all.collect::<Result<_, _>>()?)
}

fn times(server: &Server, is: impl Fn(&Value) -> bool) -> Tested<usize> {
    Ok(lines(server)?.iter().filter(|line| is(line)).count())
}

/// A server with a terminal that shows what is typed.
struct Here {
    server: Server,
    owner: Client,
    looker: Client,
    work: SessionKey,
    block: BlockKey,
}

impl Here {
    fn new() -> Self {
        let server = Server::new();
        let mut owner = Client::new(&server.socket());
        let work = session(&mut owner, "work");
        let program = command(&["/bin/cat"]);
        let block = made(&owner.done(&Request::open_tab(work, None, &OpenTab::of(program))));
        let looker = Client::that_looks(&server.socket());
        Self {
            server,
            owner,
            looker,
            work,
            block,
        }
    }

    fn at(&self) -> Target {
        Target::Block(wire::BlockRef {
            host: same(&self.owner.host),
            block: same(&self.block),
        })
    }

    /// Do one thing of each kind that a client can do here.
    fn does(&mut self, what: &str) -> Tested {
        let (at, once) = (self.at(), OperationId::from_bytes(rand_bytes()));
        match what {
            "APPLY session_rename" => {
                let name = format!("n{}", u64::from_le_bytes(rand_bytes()[..8].try_into()?));
                self.owner.done(&Request::rename_session(self.work, name));
            }
            CLIPBOARD => {
                let text = "hi".to_owned();
                let args = serde_json::to_vec(&ClipboardArgs { text })?;
                let args = wire::Opaque::new(CLIPBOARD_ARGS, args);
                let given = self.owner.call(at, CLIPBOARD, args, once, false);
                given.map_err(|no| no.message)?;
            }
            "input.lease" => {
                let held = self.owner.lease(self.block, ask::Hold::Take, None);
                held.map_err(|no| no.message)?;
                let free = self.owner.lease(self.block, ask::Hold::Release, None);
                free.map_err(|no| no.message)?;
            }
            SIGNAL => {
                let no = self
                    .looker
                    .signal(self.block, SIGNAL, Signal::Interrupt, once, false);
                no.unwrap_err();
            }
            other => return Err(other.into()),
        }
        Ok(())
    }
}

/// Each of them has one more line at the moment of its answer, however slow
/// the writer is.
#[test]
fn a_line_is_in_the_log_before_the_answer_goes_out() -> Tested {
    if !has_a_writer() {
        return Ok(());
    }
    let mut here = Here::new();
    let writer = writer(&here.server)?;
    for what in ["APPLY session_rename", CLIPBOARD, "input.lease", SIGNAL] {
        let is = |line: &Value| line["action"] == *what || line["kind"] == *what;
        let before = times(&here.server, is)?;
        kill(writer, Tell::SIGSTOP)?;
        let (answered, woken) = wakes(writer);
        here.does(what)?;
        let after = times(&here.server, is)?;
        // Nobody hears it when the writer went on before.
        answered.send(()).ok();
        let too_early = woken.join().map_err(|_| "no one wakes it")??;
        assert!(after > before, "{what}: answered without its line");
        assert!(!too_early, "{what}: it did not wait");
    }
    let said = phux(&here.server, &["audit", "verify"]);
    assert_eq!(said.code, Some(0), "{said:?}");
    Ok(())
}

/// Only that one answer waits, and not for ever.
#[test]
fn a_writer_that_hangs_holds_up_nobody_else_and_no_answer_for_long() -> Tested {
    if !has_a_writer() {
        return Ok(());
    }
    let mut here = Here::new();
    let view = here.owner.open_view(here.block, Some((80, 24)));
    let seen = here.looker.open_view(here.block, None);
    let writer = writer(&here.server)?;
    kill(writer, Tell::SIGSTOP)?;

    let since = Instant::now();
    here.owner.send(ask::LeaseClaim {
        request_id: 77_000,
        caller: None,
        block: wire::BlockRef {
            host: same(&here.owner.host),
            block: same(&here.block),
        },
        claim: ask::Hold::Take,
        for_ms: None,
        asked_by: None,
    });
    let is_answer = |said: &ToClient| matches!(said, ToClient::Done(ok) if ok.request_id == 77_000);
    here.owner.type_in(view, "typed");
    while !here.owner.views[&view].text().contains("typed") {
        let said = here.owner.hear();
        assert!(
            !is_answer(&said) || since.elapsed() > A_WHILE,
            "it did not wait"
        );
    }
    here.looker.shows(seen, "typed");
    here.looker.host_view();
    let others = since.elapsed();
    while !is_answer(&here.owner.hear()) {
        assert!(since.elapsed() < SOON, "no answer");
    }
    let answered = since.elapsed();
    assert!(others < answered, "{others:?} {answered:?}");

    // From now on nothing waits for it, and doctor says that there is a gap.
    let quick = Instant::now();
    here.does("APPLY session_rename")?;
    assert!(quick.elapsed() < answered, "{:?}", quick.elapsed());
    let log = |server: &Server| -> Tested<Value> {
        let said = phux(server, &["doctor", "--json"]).out;
        let said: Value = serde_json::from_str(&said)?;
        let checks = said["checks"].as_array().ok_or("no checks")?;
        let found = checks.iter().find(|check| check["name"] == "audit");
        Ok(found.ok_or("no check")?["status"].clone())
    };
    assert_eq!(log(&here.server)?, "warn");

    // Once it goes on and says so, answers wait for it again, and all of it is
    // there, once.
    kill(writer, Tell::SIGCONT)?;
    until("the log is well", || {
        (log(&here.server).unwrap() == "pass").then_some(())
    });
    here.does("APPLY session_rename")?;
    let renames = times(&here.server, |line| {
        line["action"] == "APPLY session_rename"
    })?;
    assert_eq!(renames, 2);
    Ok(())
}

/// The server and its writer die at the moment of an answer, fifty times.
#[test]
fn what_was_answered_is_in_the_log_after_a_crash() -> Tested {
    if !has_a_writer() {
        return Ok(());
    }
    let mut server = Server::new();
    let work = session(&mut Client::new(&server.socket()), "work");
    for round in 0..50 {
        let mut owner = Client::new(&server.socket());
        let mut looker = Client::that_looks(&server.socket());
        let writer = writer(&server)?;
        let rename = |to: &str| Request::rename_session(work, format!("{to}{round}"));
        if round % 2 == 0 {
            owner.done(&rename("n"));
        } else {
            let once = OperationId::from_bytes(rand_bytes());
            looker.apply(once, &rename("no")).unwrap_err();
        }
        // First, as it would still write what it was told.
        kill(writer, Tell::SIGKILL)?;
        server.crash();
    }
    let count = |kind: &str| {
        times(&server, |line| {
            line["kind"] == kind
                && line["action"]
                    .as_str()
                    .is_some_and(|is| is.starts_with("APPLY"))
                && line["action"] != json!("APPLY session_create")
        })
    };
    assert_eq!((count("command")?, count("command.refused")?), (25, 25));
    let said = phux(&server, &["audit", "verify"]);
    assert_eq!(said.code, Some(0), "{said:?}");
    Ok(())
}

/// What the writer has not written yet is not lost, and not there twice, when
/// another server takes over, whether that writer goes on or not.
#[test]
fn an_upgrade_loses_no_line_that_waits() -> Tested {
    if !has_a_writer() {
        return Ok(());
    }
    let mut here = Here::new();
    let is = |line: &Value| line["action"] == "APPLY session_rename";
    for (round, goes_on) in [true, false].into_iter().enumerate() {
        let writer = writer(&here.server)?;
        kill(writer, Tell::SIGSTOP)?;
        let mut owner = Client::new(&here.server.socket());
        let rename = Request::rename_session(here.work, format!("u{round}"));
        owner.send(ask::Apply {
            request_id: 1,
            caller: None,
            operation: same(&OperationId::from_bytes(rand_bytes())),
            op: Box::new(same(rename.op())),
            options: None,
            asked_by: None,
        });
        // It is done by the time that another one sees it.
        until("the new name", || {
            let view = here.looker.host_view();
            let all = view.sessions.iter();
            all.map(|one| &one.session.name)
                .any(|name| *name == format!("u{round}"))
                .then_some(())
        });
        let woken = goes_on.then(|| wakes(writer));
        let said = phux(&here.server, &["upgrade", "--json"]);
        assert_eq!(said.code, Some(0), "{said:?}");
        if let Some((answered, woken)) = woken {
            answered.send(()).ok();
            woken.join().map_err(|_| "no one wakes it")??;
        }
        here.looker = Client::that_looks(&here.server.socket());
        here.owner = Client::new(&here.server.socket());
        // Behind all that the last one left.
        here.owner
            .lease(here.block, ask::Hold::Take, None)
            .map_err(|no| no.message)?;
        assert_eq!(times(&here.server, is)?, round + 1, "{goes_on}");
    }
    let said = phux(&here.server, &["audit", "verify"]);
    assert_eq!(said.code, Some(0), "{said:?}");
    Ok(())
}
