//! Killed at random moments, with nothing arranged beforehand.

use std::collections::BTreeSet;
use std::io::BufRead as _;
use std::io::BufReader;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;

use phux_core::Stamp;
use phux_core::block::CreatorName;
use phux_core::block::Model;
use phux_core::block::Op;
use phux_server::org_store::v2::Beside;
use phux_server::org_store::v2::Store;

use crate::host::Host;
use crate::server::busy_and;
use crate::support::copy;
use crate::support::crashed;
use crate::support::register;

const CHILD: &str = "STORE2_KILLED";

/// Commits and registers until it is killed.
#[test]
fn endless_child() {
    let Some(path) = std::env::var_os(CHILD) else {
        return;
    };
    let opened = Store::open(Path::new(&path), Stamp(10)).unwrap();
    let mut store = opened.store;
    let mut seq = opened.journal_seq;
    let forget = |model: Model| {
        let mut rows = model.into_rows();
        rows.receipts.clear();
        Model::load(rows).unwrap()
    };
    let mut model = forget(opened.model);
    let tab = model.tabs().next().unwrap();
    let (tab, session) = (tab.key, tab.session);
    let name: CreatorName = "acme.kill".parse().unwrap();
    let mut out = std::io::stdout();
    writeln!(out, "\nready").unwrap();
    loop {
        seq += 1;
        let mut host = Host::new();
        host.model = model;
        host.now = 2_000_000 + seq;
        // Two rows that must move together.
        let mut all = host.ok(Op::SessionRename {
            session,
            name: format!("s{seq}"),
        });
        let second = host.ok(Op::TabRename {
            tab,
            name: Some(format!("t{seq}")),
        });
        all.transition.deltas.extend(second.transition.deltas);
        all.transition.receipt = None;
        model = forget(host.model);
        store
            .commit(&all.transition, &Beside::default(), seq, Stamp(host.now))
            .unwrap();
        writeln!(out, "kept {seq}").unwrap();
        let given = register(&mut store, &name, 1, &BTreeSet::new());
        writeln!(out, "given {given}").unwrap();
        out.flush().unwrap();
    }
}

#[test]
fn killed_at_random_moments() {
    let server = busy_and(false);
    let (dir, path) = copy(&server.path());
    let copies = tempfile::tempdir().unwrap();
    let mut wait = 7_u64;
    let (mut kept, mut given) = (0, 0);
    for _ in 0..25 {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "kills::endless_child", "--nocapture"])
            .env(CHILD, &path)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap() == "ready"));
        wait = wait * 7_919 % 60_013;
        std::thread::sleep(Duration::from_micros(wait));
        child.kill().unwrap();
        child.wait().unwrap();
        for line in lines.map_while(Result::ok) {
            // The last line may be cut short, and is then no larger.
            let number = |line: &str, word: &str| line.strip_prefix(word)?.parse::<u64>().ok();
            kept = number(&line, "kept ").unwrap_or(kept).max(kept);
            if let Some(new) = number(&line, "given ") {
                given = new.max(given);
            }
        }
        let opened = Store::open(&crashed(&path, copies.path()), Stamp(10)).unwrap();
        assert!(!opened.mended, "{:?}", opened.unseen);
        let seq = opened.journal_seq;
        assert!(seq >= kept, "{seq} left of {kept}");
        let named = |name: String| opened.model.sessions().any(|s| s.name == name);
        let tabbed = |name: String| opened.model.tabs().any(|t| t.name.as_ref() == Some(&name));
        if kept > 0 {
            assert!(
                named(format!("s{seq}")) && tabbed(format!("t{seq}")),
                "{seq}"
            );
            let name = "acme.kill".parse().unwrap();
            // Killed before its first registration, there is no such creator.
            let creator = opened.store.creator(&name).unwrap();
            let last = creator.map_or(0, |creator| creator.generation.0);
            assert!(last >= given, "{last} left of {given}");
        }
    }
    println!("{kept} commits and {given} registrations over 25 kills");
    assert!(kept > 50, "{kept}");
    drop(dir);
}
