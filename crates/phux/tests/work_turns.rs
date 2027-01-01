//! Two phux programs take turns on one work store while keepers are killed: the
//! Rust one, and the one that is judged (`just cli-judge`), which is else the same.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, reason = "test assertions")]
#![allow(clippy::print_stdout, reason = "how often they took turns")]
#[path = "common/ambient.rs"]
mod common;
#[path = "common/runner.rs"]
mod runner;

use std::collections::{HashMap, HashSet};
use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use phux_work::{Endpoint, ReadMail, Store};
use serde_json::Value;

const PROFILE: &str = "turns-test";
const WORKERS: usize = 4;
const LASTS: Duration = Duration::from_secs(6);

struct Turns {
    root: tempfile::TempDir,
    at: Endpoint,
    programs: [PathBuf; 2],
    ends: Instant,
    /// The last fence that somebody was told.
    fence: AtomicU64,
    taken: Mutex<HashSet<String>>,
}

impl Turns {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("phux-turns-")
            .tempdir_in("/tmp")
            .unwrap();
        let judged = PathBuf::from(runner::phux_bin());
        Self {
            at: Endpoint::new(
                &root.path().join(format!("state/phux-{PROFILE}")),
                &root.path().join(format!("run/phux-{PROFILE}")),
            ),
            root,
            programs: [runner::serving(&judged), judged],
            ends: Instant::now() + LASTS,
            fence: AtomicU64::new(0),
            taken: Mutex::default(),
        }
    }

    fn command(&self, program: usize, who: &str) -> Command {
        let root = self.root.path();
        let mut cmd = common::phux_cmd(self.programs[program % 2].to_str().unwrap());
        cmd.env("HOME", root)
            .env("XDG_STATE_HOME", root.join("state"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_RUNTIME_DIR", root.join("run"))
            .env("PHUX_PROFILE", PROFILE)
            .env("PHUX_AGENT_ADDRESS", who)
            .env("PHUX_WORK_IDLE_EXIT_SECS", "2");
        cmd
    }

    /// The answer, or `None` when its keeper was killed.
    fn says(&self, program: usize, who: &str, args: &[&str]) -> Option<Value> {
        let said = self.command(program, who).args(args).output().unwrap();
        if said.status.success() {
            return Some(serde_json::from_slice(&said.stdout).unwrap());
        }
        let error: Value = serde_json::from_slice(&said.stderr)
            .unwrap_or_else(|_| panic!("program {program} {args:?}: {said:?}"));
        let code = error["error"]["code"].as_str().unwrap();
        let is_lost = ["mission_store", "mission_busy"].contains(&code);
        assert!(is_lost, "program {program} {args:?}: {error}");
        None
    }

    /// Sends a letter and sends it again until somebody says that it is there.
    fn sends(&self, program: usize, who: &str, operation: &str) -> String {
        let args = [
            &["mail", "send", who, "-t", "turns", "--letter-only"][..],
            &["-m", operation, "--operation-id", operation, "--json"],
        ]
        .concat();
        let until = Instant::now() + Duration::from_secs(30);
        let mut turn = program;
        let sent = loop {
            if let Some(sent) = self.says(turn, who, &args) {
                break sent;
            }
            assert!(Instant::now() < until, "{operation} is never sent");
            turn += 1;
        };
        let id = sent["mail"]["id"].as_str().unwrap().to_owned();
        if let Some(again) = self.says(turn + 1, who, &args) {
            assert_eq!(again["replayed"], true, "{again}");
            assert_eq!(again["mail"]["id"], *id, "{again}");
        }
        id
    }

    fn claims(&self, program: usize, who: &str, path: &str) {
        let before = self.fence.load(Ordering::SeqCst);
        let Some(got) = self.says(program, who, &["claim", "take", path, "--json"]) else {
            return;
        };
        let fence = got["claim"]["claims"][0]["fence"].as_u64().unwrap();
        assert!(fence > before, "{fence} came after {before}");
        self.fence.fetch_max(fence, Ordering::SeqCst);
        let release = ["claim", "release", &fence.to_string(), "--json"];
        if let Some(gone) = self.says(program + 1, who, &release) {
            assert_eq!(gone["released"], 1, "{gone}");
        }
    }

    fn takes(&self, program: usize, who: &str) {
        let wait = ["mail", "wait", "--timeout", "0", "--json"];
        let Some(got) = self.says(program, who, &wait) else {
            return;
        };
        for letter in got["mail"].as_array().unwrap() {
            let id = letter["id"].as_str().unwrap().to_owned();
            let is_first = self.taken.lock().unwrap().insert(id);
            assert!(is_first, "taken twice: {letter}");
        }
    }

    /// What one of them was told is there: the letter of each operation.
    fn works(&self, worker: usize) -> HashMap<String, String> {
        let who = format!("worker-{worker}");
        let mut sent = HashMap::new();
        // From 1, since all zeros are no id.
        for round in 1_usize.. {
            if Instant::now() > self.ends {
                break;
            }
            let operation = format!("{worker:016x}{round:016x}");
            sent.insert(
                operation.clone(),
                self.sends(worker + round, &who, &operation),
            );
            self.claims(worker + round, &who, &format!("/{operation}"));
            self.takes(worker + round + 1, &who);
        }
        sent
    }

    /// Starts keepers of either program, and ends whichever has the store.
    fn disturbs(&self) -> [usize; 2] {
        let mut had_it = [0, 0];
        for round in 0_usize.. {
            if Instant::now() > self.ends {
                break;
            }
            let program = round / 2;
            self.dismisses();
            let keeper = Kept::starts(self.command(program, "nobody"));
            let lives = Duration::from_millis(40 + 37 * (round as u64 % 7));
            if keeper.outlives(lives) {
                had_it[program % 2] += 1;
            }
            // What was kept is killed here, whatever it does just now.
        }
        had_it
    }

    /// A caller of another build sends the keeper away, and has nothing done.
    /// Says whether there was one.
    fn dismisses(&self) -> bool {
        let Ok(mut keeper) = UnixStream::connect(&self.at.socket) else {
            return false;
        };
        let wait = Some(Duration::from_secs(5));
        keeper.set_read_timeout(wait).unwrap();
        let line = r#"{"build":"another","request":{"op":"claims","path":null,"holder":null}}"#;
        let mut said = String::new();
        if writeln!(keeper, "{line}").is_ok() {
            // It may be killed on it.
            BufReader::new(keeper).read_line(&mut said).ok();
        }
        assert!(said.is_empty() || said.contains("stale"), "{said}");
        true
    }
}

/// A keeper that this test started, which ends with it.
struct Kept {
    child: Child,
    /// The other end of its output, which ends with it.
    says: UnixStream,
}

impl Kept {
    fn starts(mut keeper: Command) -> Self {
        let (says, output) = UnixStream::pair().unwrap();
        keeper.arg("keeper").stdout(OwnedFd::from(output));
        let child = keeper.spawn().unwrap();
        Self { child, says }
    }

    /// Whether it still runs after this time.
    fn outlives(&self, time: Duration) -> bool {
        self.says.set_read_timeout(Some(time)).unwrap();
        let read = (&self.says).read(&mut [0]);
        read.is_err_and(|why| why.kind() == ErrorKind::WouldBlock)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// What the store has once nobody uses it any more, as the Rust program reads it.
fn holds_what_was_said(turns: &Turns, sent: &HashMap<String, String>) {
    let until = Instant::now() + Duration::from_secs(20);
    while turns.dismisses() {
        assert!(Instant::now() < until, "a keeper does not go");
        std::thread::yield_now();
    }
    let mut store = Store::open(&turns.at.store).unwrap();
    let mut there = HashMap::new();
    for worker in 0..WORKERS {
        let asked = ReadMail {
            reader: format!("worker-{worker}"),
            thread: None,
            all: true,
            mark_read: false,
            limit: 0,
        };
        for letter in store.read_mail(&asked).unwrap() {
            let twice = there.insert(letter.body.clone(), letter.id.to_hex());
            assert!(twice.is_none(), "{} is there twice", letter.body);
        }
    }
    assert_eq!(&there, sent);
    drop(store);
    assert!(is_whole(&turns.at.store), "the file is damaged");
}

fn is_whole(store: &Path) -> bool {
    let file = rusqlite::Connection::open(store).unwrap();
    let said: String = file
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    said == "ok"
}

#[test]
fn two_programs_take_turns_and_nothing_is_lost_or_done_twice() {
    let turns = Turns::new();
    let (sent, had_it) = std::thread::scope(|all| {
        let workers: Vec<_> = (0..WORKERS)
            .map(|worker| {
                let turns = &turns;
                all.spawn(move || turns.works(worker))
            })
            .collect();
        let disturbed = all.spawn(|| turns.disturbs());
        let sent: HashMap<_, _> = workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect();
        (sent, disturbed.join().unwrap())
    });
    println!(
        "{} letters, fence {:?}, keepers killed with the store {had_it:?}",
        sent.len(),
        turns.fence
    );
    assert!(sent.len() > WORKERS, "only {} letters", sent.len());
    assert!(had_it.iter().all(|times| *times > 0), "{had_it:?}");
    holds_what_was_said(&turns, &sent);
}
