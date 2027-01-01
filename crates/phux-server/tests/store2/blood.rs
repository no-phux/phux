//! The store in Blood (`blood/store`) against this one: what either wrote, the
//! other reads, and both make the same of damage.
//!
//! `bun tools/main.ts blood-store` builds the program and runs these.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use phux_core::Stamp;
use phux_server::org_store::v2::{Beside, SetAside, Store, Whose};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::Value as Json;
use tempfile::TempDir;

use crate::newer::{record, write_as_newer};
use crate::server::{busy, busy_and};
use crate::support::{copy, crashed, raw, reseal};

mod damage;
mod odd;

const NOW: Stamp = Stamp(5_000);

fn program() -> PathBuf {
    std::env::var_os("STORE2_BLOOD")
        .expect("STORE2_BLOOD names the built blood/store")
        .into()
}

fn blood(args: &[&str]) -> (bool, String) {
    let now = NOW.0.to_string();
    let ran = Command::new(program()).args(args).arg(now).output();
    let ran = ran.unwrap();
    let said = String::from_utf8_lossy(&ran.stdout).into_owned();
    let odd = String::from_utf8_lossy(&ran.stderr);
    assert!(odd.is_empty(), "{args:?}: {odd}");
    (ran.status.success(), said)
}

fn blood_ok(args: &[&str]) -> String {
    let (ok, said) = blood(args);
    assert!(ok, "{args:?}: {said}");
    said
}

type Rows = BTreeMap<String, Vec<String>>;

/// Every row of every table, its checksum too. Not the order of names in the
/// columns of a damaged row, which mean the same.
fn dump(path: &Path) -> Rows {
    let db = raw(path);
    let list = "SELECT name FROM sqlite_schema WHERE type = 'table'";
    let mut tables = db.prepare(list).unwrap();
    let tables = tables.query_map([], |row| row.get::<_, String>(0));
    let tables: Vec<_> = tables.unwrap().map(Result::unwrap).collect();
    tables
        .into_iter()
        .map(|table| {
            let mut rows = rows(&db, &table);
            rows.sort();
            (table, rows)
        })
        .collect()
}

fn rows(db: &Connection, table: &str) -> Vec<String> {
    let mut all = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
    let names: Vec<_> = all.column_names().map(str::to_owned).collect();
    let rows = all.query_map([], |row| {
        let mut line = String::new();
        let mut own = false;
        for (at, name) in names.iter().enumerate() {
            // Damaged text need not be text.
            let text = match row.get_ref(at)? {
                ValueRef::Text(bytes) => bytes.escape_ascii().to_string(),
                other => {
                    // The checksum covers the columns as they are written.
                    if !(table == "quarantine" && name == "sum") {
                        write!(line, "{other:?} ").unwrap();
                    }
                    continue;
                }
            };
            own |= text == "journal_seq" || text == "log";
            line += &match (table, name.as_str()) {
                ("quarantine", "columns") => {
                    let json: Result<Json, _> = serde_json::from_str(&text.replace("\\\"", "\""));
                    json.map_or(text, |json| json.to_string())
                }
                // What a parser says of text that is no record is its own.
                ("quarantine", "reason") if is_a_parsers(&text) => "unreadable".to_owned(),
                _ => text,
            };
            line.push(' ');
        }
        Ok((!own).then_some(line))
    });
    rows.unwrap().filter_map(Result::unwrap).collect()
}

/// Whether serde or `blood/wire` says this of a text.
fn is_a_parsers(reason: &str) -> bool {
    let words = [" at line ", " is damaged: ", "does not know a"];
    // `Facts has no controllable`: a record's own name comes first.
    let is_record = reason.contains(" has no ") && reason.starts_with(char::is_uppercase);
    is_record || words.iter().any(|word| reason.contains(word))
}

/// A store with a row in every table.
fn full() -> (TempDir, PathBuf, phux_core::block::Model) {
    let mut server = busy();
    let (block, run) = {
        let block = server.host.model.blocks().find(|b| b.run.is_some());
        let block = block.unwrap();
        (block.key, block.run.as_ref().unwrap().id)
    };
    let beside = Beside {
        homes: vec![((block, run), [[3; 32], [4; 32]])],
        ..Beside::default()
    };
    let next = server.done.len() as u64 + 1;
    let now = server.now();
    let none = phux_core::block::Transition::default();
    server.store.commit(&none, &beside, next, now).unwrap();
    for (kind, at) in [("host", &[][..]), ("block", block.as_bytes())] {
        let value = Some(&b"\x00\xffvalue"[..]);
        server.store.data_put(kind, at, "k", value, None).unwrap();
    }
    server.store.put_absent("phone", Some(b"left")).unwrap();
    let path = server.path();
    let (dir, model, _) = server.stop();
    let db = raw(&path);
    // Nobody writes these two yet.
    db.execute_batch(
        "INSERT INTO hosts VALUES (x'01', 'label', '{}', x'');
         INSERT INTO callers VALUES (x'02', x'03', '{}', x'');",
    )
    .unwrap();
    reseal(&db, "hosts");
    reseal(&db, "callers");
    drop(db);
    for (table, rows) in dump(&path) {
        assert!(!rows.is_empty() || table == "quarantine", "{table}");
    }
    (dir, path, model)
}

#[test]
#[ignore = "needs blood/store"]
fn it_writes_everything_again_as_it_was() {
    let (_dir, path, model) = full();
    let before = dump(&path);
    let said = blood_ok(&["again", path.to_str().unwrap()]);
    assert!(said.contains("writes"), "{said}");
    assert_eq!(dump(&path), before);
    let opened = Store::open(&path, NOW).unwrap();
    assert!(!opened.mended, "{:?}", opened.unseen);
    assert_eq!(opened.model, model);
    assert_eq!(opened.store.homes().unwrap().len(), 1);
}

#[test]
#[ignore = "needs blood/store"]
fn a_store_that_it_makes_is_ours() {
    let (dir, path, model) = full();
    let made = dir.path().join("made.sqlite3");
    let (from, to) = (path.to_str().unwrap(), made.to_str().unwrap());
    blood_ok(&["new", to, from]);
    let opened = Store::open(&made, NOW).unwrap();
    assert!(!opened.mended, "{:?}", opened.unseen);
    assert_eq!(opened.model, model);
    let (was, is) = (dump(&path), dump(&made));
    for table in [
        "sessions",
        "tabs",
        "blocks",
        "payloads",
        "closes",
        "owed",
        "stops",
        "externals",
        "receipts",
    ] {
        assert_eq!(is[table], was[table], "{table}");
    }
    let (ok, said) = blood(&["check", to]);
    assert!(!ok && said.contains("held by another"), "{said}");
    // And once more in the place of that one, which stays.
    drop(opened);
    let said = blood_ok(&["anew", to, from]);
    assert!(said.contains("kept "), "{said}");
    assert_eq!(dump(&made), is);
}

/// It writes back whatever it does not know, at any depth and in any column.
#[test]
#[ignore = "needs blood/store"]
fn what_a_newer_build_wrote_survives_its_writes() {
    let (_dir, path, model) = full();
    let block = model.blocks().next().unwrap();
    let tab = model.tabs().next().unwrap();
    let keys = [
        ("sessions", tab.session.as_bytes()),
        ("tabs", tab.key.as_bytes()),
        ("blocks", block.key.as_bytes()),
    ];
    let wrote = write_as_newer(&path, keys);
    let said = blood_ok(&["again", path.to_str().unwrap()]);
    assert!(said.contains("writes"), "{said}");
    for (table, key) in keys {
        assert_eq!(record(&path, table, key), wrote[table], "{table}");
        let sql = format!("SELECT COUNT(*) FROM {table} WHERE later = x'00ff'");
        let kept: i64 = raw(&path).query_row(&sql, [], |row| row.get(0)).unwrap();
        assert_eq!(kept, 1, "{table}");
    }
    let opened = Store::open(&path, NOW).unwrap();
    assert!(!opened.mended, "{:?}", opened.unseen);
}

type Damage = (&'static str, fn(&Path));

/// A copy that either makes is a backup for both, and both go on past the same
/// numbers after it.
#[test]
#[ignore = "needs blood/store"]
fn both_restore_the_same_from_a_copy_of_either() {
    let (_dir, path, model) = full();
    let server = Store::open(&path, NOW).unwrap();
    let ours = server.store.snapshot("try").unwrap();
    // While our server has it open.
    let its = blood_ok(&["snapshot", path.to_str().unwrap()]);
    let its = PathBuf::from(its.trim_end());
    drop(server);
    assert_eq!(dump(&its), dump(&ours));
    assert_eq!(its.parent(), ours.parent());
    let damage: [Damage; 3] = [
        ("whole", |_| {}),
        ("gone", |path| std::fs::remove_file(path).unwrap()),
        ("damaged", |path| {
            let mut bytes = std::fs::read(path).unwrap();
            bytes[4096..].fill(0x5a);
            std::fs::write(path, bytes).unwrap();
        }),
    ];
    for (backup, (what, damage)) in [&ours, &its]
        .into_iter()
        .flat_map(|b| damage.map(|d| (b, d)))
    {
        let ((_a, one), (_b, two)) = (copy(&path), copy(&path));
        damage(&one);
        damage(&two);
        let done = Store::restore(&one, backup, Whose::ThisHost, NOW).unwrap();
        let (to, from) = (two.to_str().unwrap(), backup.to_str().unwrap());
        let said = blood_ok(&["restore", to, from]);
        assert_eq!(
            said.contains("uncertain"),
            !done.is_certain,
            "{what}: {said}"
        );
        assert_eq!(said.matches("kept ").count(), done.kept.len(), "{what}");
        assert_eq!(dump(&two), dump(&one), "{what}");
        let opened = Store::open(&two, NOW).unwrap();
        assert!(!opened.mended, "{what}: {:?}", opened.unseen);
        assert_eq!(opened.model.sessions().count(), model.sessions().count());
    }
}

/// What is at the end of a write that the kernel stops at byte `limit` of any
/// file: a dead process, or one whose writes fail from there on.
fn stopped_at(limit: u64, path: &Path, dies: bool) -> (bool, String) {
    let ignore = if dies { "" } else { "trap '' XFSZ; " };
    // Blocks of 512 bytes, in every POSIX shell but Bash.
    let script = format!("{ignore}ulimit -c 0; ulimit -f {limit}; exec \"$0\" again \"$1\" 5000");
    let mut dash = Command::new("dash");
    let ran = dash.args(["-c", &script]).arg(program()).arg(path);
    let ran = ran.output().unwrap();
    let said = String::from_utf8_lossy(&ran.stdout).into_owned();
    assert!(ran.status.success() || dies || !said.is_empty(), "{ran:?}");
    (ran.status.success(), said)
}

/// At each half kilobyte that it writes, in the log and in the store.
#[test]
#[ignore = "needs blood/store"]
fn stopped_at_any_write_of_a_commit() {
    let (_dir, path, model) = full();
    let seq = Store::open(&path, NOW).unwrap().journal_seq + 1;
    let (mut old, mut new, mut failed) = (0, 0, 0);
    // Each page goes into the log with a header before it, and into the store
    // at its own place: the steps come to another part of a page each time.
    for limit in (0..600).step_by(13) {
        for dies in [true, false] {
            let (_dir, path) = copy(&path);
            let (ok, said) = stopped_at(limit, &path, dies);
            let opened = Store::open(&path, NOW).unwrap();
            assert!(
                opened.unseen.is_empty() || dies,
                "{limit}: {:?}",
                opened.unseen
            );
            assert_eq!(opened.model, model, "{limit}");
            let is_new = opened.journal_seq == seq;
            assert!(is_new || opened.journal_seq == seq - 1);
            // What it said is done is there.
            assert!(is_new || !said.contains(" writes"), "{limit}: {said}");
            old += u32::from(!is_new);
            new += u32::from(is_new);
            failed += u32::from(!ok);
        }
    }
    println!("{old} old and {new} new, {failed} stopped");
    assert!(old > 5 && new > 5 && failed > 5, "{old} {new} {failed}");
}

/// Killed while it commits. What it said is kept is there, whole.
#[test]
#[ignore = "needs blood/store"]
fn killed_at_random_moments() {
    let server = busy_and(false);
    let (_dir, path) = copy(&server.path());
    let copies = tempfile::tempdir().unwrap();
    let (mut wait, mut kept) = (7_u64, 0);
    let kills = std::env::var("STORE2_KILLS").ok();
    let kills: u64 = kills.map_or(40, |kills| kills.parse().unwrap());
    for turn in 0..kills {
        let mut child = Command::new(program())
            .args(["endless", path.to_str().unwrap(), "2000000"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap() == "ready"));
        // It is some commits ahead of what it says, in the middle of anything.
        wait = wait * 7_919 % 60_013;
        // Every fourth time long enough to fold the log in, some times over.
        let most = if turn % 4 == 3 { 1_500 } else { 41 };
        let most = usize::try_from(wait % most).unwrap();
        let heard: Vec<_> = lines.by_ref().take(most).map_while(Result::ok).collect();
        child.kill().unwrap();
        child.wait().unwrap();
        for line in heard.into_iter().chain(lines.map_while(Result::ok)) {
            // The last line may be cut short, and is then no larger.
            let seq = line.strip_prefix("kept ").and_then(|n| n.parse().ok());
            kept = seq.unwrap_or(kept).max(kept);
        }
        let opened = Store::open(&crashed(&path, copies.path()), Stamp(10)).unwrap();
        // A kill between folding the log in and saying so looks as if it had
        // been emptied. Nothing is lost then, and the store only says so.
        let is_only_said = |aside: &SetAside| aside.reason.contains("is empty and should not be");
        assert!(
            opened.unseen.iter().all(is_only_said),
            "{:?}",
            opened.unseen
        );
        let seq = opened.journal_seq;
        assert!(seq >= kept, "{seq} left of {kept}");
        if kept > 0 {
            let (session, tab) = (format!("s{seq}"), format!("t{seq}"));
            assert!(opened.model.sessions().any(|s| s.name == session));
            assert!(opened.model.tabs().any(|t| t.name.as_deref() == Some(&tab)));
        }
    }
    println!("{kept} commits over {kills} kills");
    assert!(kept > 100, "{kept}");
}
