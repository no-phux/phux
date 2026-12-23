//! A process that dies at a write leaves the old state or the new one.
//!
//! The kernel does the killing. A limit on how far into a file a process may
//! write ends it with SIGXFSZ at the first write past the limit, after the
//! part before it went through. Moving the limit through the write-ahead file
//! and the store itself therefore stops a real server at each of its writes,
//! and halfway through them. This is a process that dies, not a machine that
//! loses power: what was written is still there.

use std::io::Write as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::Command;

use phux_core::Stamp;
use phux_core::block::{CreatorName, Model, Op, Transition};
use phux_server::org_store::v2::{Error, Registration, Seed, Store};

use rustix::process::{Resource, Rlimit, Signal, getrlimit, setrlimit};

use crate::host::stack_of;
use crate::server::{Server, beside_of, busy, busy_and, plain};
use crate::support::crashed;

const CHILD: &str = "STORE2_CHILD";
const SAID: &str = "the store says it is written";
const PAGE: u64 = 4096;

const NOW: Stamp = Stamp(500_000);

/// The state every child starts from and the one it writes: a tab of three
/// blocks in one request, with bytes beside it.
fn story() -> (Server, Transition, Model) {
    let mut server = busy_and(false);
    let old = server.host.model.clone();
    let work = old.sessions().last().unwrap().key;
    let applied = server.host.ok(Op::TabOpen {
        session: work,
        index: Some(0),
        tab: phux_core::block::NewTab {
            name: Some("three at once".to_owned()),
            locked: false,
            layout: stack_of(vec![plain(), plain(), plain()], 1),
        },
    });
    let new = std::mem::replace(&mut server.host.model, old);
    (server, applied.transition, new)
}

fn said() {
    let mut out = std::io::stdout();
    writeln!(out, "{SAID}").unwrap();
    out.flush().unwrap();
}

const fn registration<'a>(
    name: &'a CreatorName,
    held: &'a std::collections::BTreeSet<phux_core::block::CreatorGeneration>,
) -> Registration<'a> {
    Registration {
        creator: name,
        declaration: "declared",
        proof_hash: [1; 32],
        held,
    }
}

/// Not a test by itself: what the children of the others run.
#[test]
fn child() {
    let Ok(role) = std::env::var(CHILD) else {
        return;
    };
    let mut role = role.splitn(3, ' ');
    let (what, limit) = (role.next().unwrap(), role.next().unwrap());
    let path = Path::new(role.next().unwrap());
    let (server, transition, _) = story();
    let seed = Seed::new(server.host.model.into_rows());
    let limit = limit.parse().unwrap();
    let next = server.done.len() as u64 + 1;
    drop(server.store);
    match what {
        "commit" => {
            let mut store = Store::open(path, NOW).unwrap().store;
            stop_at(limit);
            store
                .commit(&transition, &beside_of(&transition), next, NOW)
                .unwrap();
            said();
            drop(store);
        }
        "register" => {
            let mut store = Store::open(path, NOW).unwrap().store;
            stop_at(limit);
            let name = "acme.new".parse().unwrap();
            store
                .register(&registration(&name, &[].into()), NOW)
                .unwrap();
            said();
            drop(store);
        }
        "open" => {
            stop_at(limit);
            let opened = Store::open(path, NOW).unwrap();
            assert!(!opened.mended);
            said();
            drop(opened);
        }
        "create" => {
            stop_at(limit);
            let store = Store::create(path, &seed, NOW).unwrap();
            said();
            drop(store);
        }
        _ => panic!("{what}"),
    }
}

#[derive(Debug, Default)]
struct Tally {
    old: usize,
    new: usize,
    killed: usize,
    killed_after: usize,
    finished: usize,
}

/// Run a child that may write files only up to `limit` bytes. Returns
/// whether it was killed and whether it said it was done.
fn run(what: &str, path: &Path, limit: u64) -> (bool, bool) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash::child", "--nocapture"])
        .env(CHILD, format!("{what} {limit} {}", path.display()))
        .output()
        .unwrap();
    let signal = output.status.signal();
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() || signal == Some(Signal::XFSZ.as_raw()),
        "{what} at {limit}: {:?} {text}",
        output.status
    );
    let done = String::from_utf8_lossy(&output.stdout).contains(SAID);
    (signal.is_some(), done)
}

/// The first write past `limit` ends this process, and leaves no core. Whoever
/// runs the tests may have set a lower limit already, which nobody may raise.
fn stop_at(limit: u64) {
    let to = |bytes| Rlimit {
        current: Some(bytes),
        maximum: Some(bytes),
    };
    let most = getrlimit(Resource::Fsize).maximum.unwrap_or(u64::MAX);
    setrlimit(Resource::Core, to(0)).unwrap();
    setrlimit(Resource::Fsize, to(limit.min(most))).unwrap();
}

/// Where to stop within each page that goes into the write-ahead file: in its
/// header, and in the page.
fn stops(from: u64, frames: u64) -> impl Iterator<Item = u64> {
    (0..frames).flat_map(move |frame| [10, 2_000].map(|at| from + frame * (PAGE + 24) + at))
}

impl Tally {
    fn count(&mut self, (killed, said): (bool, bool), new: bool) {
        self.old += usize::from(!new);
        self.new += usize::from(new);
        self.killed += usize::from(killed);
        self.killed_after += usize::from(killed && said);
        self.finished += usize::from(!killed);
    }
}

fn len(path: &Path, end: &str) -> u64 {
    let name = path.file_name().unwrap().to_str().unwrap();
    std::fs::metadata(path.with_file_name(format!("{name}{end}"))).map_or(0, |meta| meta.len())
}

#[test]
fn killed_at_any_write_of_a_commit() {
    let (server, transition, new) = story();
    let old = server.host.model.clone();
    let dir = tempfile::tempdir().unwrap();
    // Taken while it runs: SQLite goes on at the end of the write-ahead file.
    let start = |dir: &Path| crashed(&server.path(), dir);
    let path = start(dir.path());
    let next = server.done.len() as u64 + 1;
    let mut store = Store::open(&path, NOW).unwrap().store;
    let from = len(&path, "-wal");
    store
        .commit(&transition, &beside_of(&transition), next, NOW)
        .unwrap();
    let to = len(&path, "-wal");
    drop(store);
    assert!(to > from + 8 * PAGE, "{from} to {to}");

    let mut tally = Tally::default();
    assert_eq!((to - from) % (PAGE + 24), 0);
    for limit in stops(from, (to - from) / (PAGE + 24)).chain([to]) {
        let path = start(dir.path());
        let ran = run("commit", &path, limit);
        let opened = Store::open(&path, NOW).unwrap();
        assert!(!opened.mended);
        let is_new = opened.model == new;
        assert!(is_new || opened.model == old, "neither, at {limit}");
        assert_eq!(opened.journal_seq == next, is_new);
        assert!(is_new || !ran.1, "it said it was written, at {limit}");
        for block in new.blocks().filter(|block| old.block(block.key).is_none()) {
            assert_eq!(opened.store.payload(block.key).unwrap().is_some(), is_new);
        }
        tally.count(ran, is_new);
    }
    println!("commit, {} bytes: {tally:?}", to - from);
    assert!(
        tally.old > 20 && tally.new > 0 && tally.killed >= tally.old,
        "{tally:?}"
    );
}

#[test]
fn killed_while_the_write_ahead_file_goes_into_the_store() {
    let (server, _, new) = story();
    let old = server.host.model.clone();
    let path = server.path();
    let (dir, ..) = server.stop();
    let size = len(&path, "");
    let copies = tempfile::tempdir().unwrap();
    let mut tally = Tally::default();
    for limit in (32 * 1024..=size + PAGE).step_by(6_000).chain([size * 8]) {
        let path = crashed(&path, copies.path());
        let ran = run("commit", &path, limit);
        let opened = Store::open(&path, NOW).unwrap();
        assert!(!opened.mended);
        let is_new = opened.model == new;
        assert!(is_new || opened.model == old, "neither, at {limit}");
        assert!(is_new || !ran.1, "it said it was written, at {limit}");
        tally.count(ran, is_new);
    }
    drop(dir);
    println!("checkpoint of {size} bytes: {tally:?}");
    assert!(tally.killed_after > 5 && tally.finished > 0, "{tally:?}");
}

#[test]
fn killed_at_any_write_of_a_registration() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    let path = crashed(&server.path(), dir.path());
    let opened = Store::open(&path, NOW).unwrap();
    let from = len(&path, "-wal");
    drop(opened);
    let name: CreatorName = "acme.new".parse().unwrap();
    let mut tally = Tally::default();
    for limit in stops(from, 12) {
        let path = crashed(&server.path(), dir.path());
        let ran = run("register", &path, limit);
        let mut store = Store::open(&path, NOW).unwrap().store;
        let known = store
            .creator(&name)
            .unwrap()
            .map(|creator| creator.generation.0);
        assert!(known.is_none() || known == Some(1), "{known:?}");
        assert!(
            known.is_some() || !ran.1,
            "told before it was kept, at {limit}"
        );
        assert_eq!(
            store.proven(&name, &[1; 32]).unwrap().is_some(),
            known.is_some()
        );
        let next = store
            .register(&registration(&name, &[].into()), NOW)
            .unwrap()
            .0;
        assert_eq!(next, known.unwrap_or(0) + 1);
        tally.count(ran, known.is_some());
    }
    println!("registration: {tally:?}");
    assert!(
        tally.old > 0 && tally.new > 0 && tally.killed > 0,
        "{tally:?}"
    );
}

#[test]
fn killed_at_any_write_of_making_the_store() {
    let (server, ..) = story();
    let model = &server.host.model;
    let seed = Seed::new(model.clone().into_rows());
    let mut tally = Tally::default();
    let mut unfinished = 0;
    for limit in (0..8_000).step_by(800).chain((8_000..).step_by(9_000)) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v2.sqlite3");
        let ran = run("create", &path, limit);
        let whole = match Store::open(&path, NOW) {
            Ok(opened) => {
                assert_eq!(opened.model, *model);
                assert!(!opened.mended);
                true
            }
            Err(error @ (Error::Missing(_) | Error::Unfinished(_))) => {
                assert!(!ran.1, "it said it was written, at {limit}");
                unfinished += usize::from(matches!(error, Error::Unfinished(_)));
                drop(Store::create(&path, &seed, NOW).unwrap());
                assert_eq!(Store::open(&path, NOW).unwrap().model, *model);
                false
            }
            Err(error) => panic!("at {limit}: {error}"),
        };
        tally.count(ran, whole);
        if !ran.0 {
            break;
        }
    }
    println!("making it: {tally:?}, {unfinished} unfinished");
    assert!(
        tally.finished == 1 && unfinished > 0 && tally.old > 15,
        "{tally:?}"
    );
}

/// Opening reads what a crash left, and folds it into the store.
#[test]
fn killed_at_any_write_of_opening_after_a_crash() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    let mut tally = Tally::default();
    for limit in (0..400_000).step_by(20_000).chain([u64::MAX / 4]) {
        let path = crashed(&server.path(), dir.path());
        let ran = run("open", &path, limit);
        let opened = Store::open(&path, NOW).unwrap();
        assert!(!opened.mended, "at {limit}: {:?}", opened.unseen);
        assert_eq!(opened.model, server.host.model, "at {limit}");
        tally.count(ran, true);
    }
    println!("opening: {tally:?}");
    assert!(tally.killed > 10 && tally.finished > 0, "{tally:?}");
}

#[test]
fn a_story_is_the_same_each_time() {
    let ((_, a, new_a), (_, b, new_b)) = (story(), story());
    assert_eq!((a, new_a), (b, new_b));
}
