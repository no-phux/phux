//! The log's end of the words, with a real log in a folder of its own.

use std::path::Path;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::task::JoinHandle;

use super::super::keep;
use super::super::log_words::{FromLog, LONGEST, ToLog};
use super::{SOON, Tested};
use crate::audit::{AuditRecord, tail, verify_dir};

/// 2026-01-01 at midnight, and ms from there.
const THEN: i64 = 1_767_225_600_000;

struct Server {
    to: OwnedWriteHalf,
    from: BufReader<OwnedReadHalf>,
    log: JoinHandle<std::io::Result<()>>,
    counted: Vec<u64>,
}

impl Server {
    async fn new(dir: &Path) -> Tested<Self> {
        let (words, its_words) = UnixStream::pair()?;
        let dir = dir.to_owned();
        let log = tokio::spawn(async move { keep(its_words, &dir, "1").await });
        let (from, to) = words.into_split();
        let from = BufReader::new(from);
        let mut server = Self {
            to,
            from,
            log,
            counted: Vec::new(),
        };
        assert_eq!(server.hears().await?, json!({ "log": "1" }));
        Ok(server)
    }

    async fn says(&mut self, word: &Value) -> Tested {
        Ok(self.to.write_all(format!("{word}\n").as_bytes()).await?)
    }

    async fn hears(&mut self) -> Tested<Value> {
        let mut line = String::new();
        tokio::time::timeout(SOON, self.from.read_line(&mut line)).await??;
        Ok(serde_json::from_str(&line)?)
    }

    /// Hear of it until all up to `number` is written.
    async fn wrote(&mut self, number: u64) -> Tested {
        loop {
            let said = self.hears().await?;
            let wrote = said["wrote"].as_u64().ok_or_else(|| said.to_string())?;
            assert!(wrote <= number, "{wrote} is too much");
            if wrote == number {
                return Ok(());
            }
        }
    }

    /// Hear of it up to `number`, and give the lines that are still needed.
    async fn keeps(&mut self, number: u64) -> Tested<Vec<u64>> {
        loop {
            let said = self.hears().await?;
            if said["settled"] == json!(true) {
                self.counted.clear();
            }
            let counted = said["counted"].as_array().ok_or_else(|| said.to_string())?;
            self.counted
                .extend(counted.iter().filter_map(Value::as_u64));
            if said["wrote"] == json!(number) {
                return Ok(self.counted.clone());
            }
        }
    }

    async fn ends(mut self) -> Tested {
        self.says(&json!({ "ends": true })).await?;
        Ok(tokio::time::timeout(SOON, self.log).await???)
    }
}

/// The owner does `action` at a client.
fn done(n: u64, at: i64, action: &str) -> Value {
    let actor = json!({
        "credential": null, "principal": null, "subject": null, "on_behalf_of": null,
        "transport": "local"
    });
    let entry = json!({
        "kind": "command", "actor": actor, "action": action, "target": null,
        "outcome": "allowed", "detail": { "client": 3 }
    });
    let record = json!({
        "n": n, "at": THEN + at, "client": "laptop", "folds": true, "entry": entry
    });
    json!({ "record": record })
}

/// What is in the log, all of it signed and in one chain.
fn kept(dir: &Path) -> Tested<Vec<AuditRecord>> {
    let report = verify_dir(dir)?;
    assert_eq!(report.failure, None);
    Ok(tail(dir, 100, None)?)
}

fn actions(records: &[AuditRecord]) -> Vec<&str> {
    records.iter().map(|one| one.action.as_str()).collect()
}

#[tokio::test]
async fn what_happened_is_written_once_and_when_it_did() -> Tested {
    let dir = crate::test_support::private_tempdir();
    let mut server = Server::new(dir.path()).await?;
    server.says(&json!({ "reads": "summary" })).await?;
    server.says(&done(5, 2000, "APPLY close")).await?;
    server.wrote(5).await?;
    // The edge saw this one earlier.
    server.says(&done(6, 1000, "APPLY move")).await?;
    server.says(&done(6, 1000, "APPLY move")).await?;
    server.says(&done(5, 2000, "APPLY close")).await?;
    server.says(&done(7, 3000, "APPLY name")).await?;
    server.wrote(7).await?;
    server.ends().await?;
    let mut records = kept(dir.path())?;
    // A server says nothing twice to the same log, so that is written down.
    records.retain(|one| one.action != "old");
    assert_eq!(
        actions(&records),
        ["APPLY close", "APPLY move", "APPLY name"]
    );
    assert_eq!(records[1].ts, "2026-01-01T00:00:01.000Z");

    // The next one goes on with the chain.
    let mut server = Server::new(dir.path()).await?;
    server.says(&done(8, 4000, "APPLY split")).await?;
    server.wrote(8).await?;
    server.ends().await?;
    let records = kept(dir.path())?;
    assert_eq!(actions(&records).last(), Some(&"APPLY split"));
    let old = records.iter().filter(|one| one.action == "old");
    let old: Option<u64> = old.map(|one| one.detail["count"].as_u64()).sum();
    assert_eq!(old, Some(2));
    Ok(())
}

#[tokio::test]
async fn what_is_only_counted_is_not_said_to_be_written() -> Tested {
    let dir = crate::test_support::private_tempdir();
    let mut server = Server::new(dir.path()).await?;
    server.says(&json!({ "reads": "summary" })).await?;
    server.says(&done(1, 0, "APPLY close")).await?;
    for n in 2..5 {
        server.says(&done(n, 1000, "HOST_READ")).await?;
    }
    server.says(&done(5, 2000, "APPLY move")).await?;
    assert_eq!(server.keeps(5).await?, [2, 3, 4]);
    // The minute after has the next one alone.
    server.says(&done(6, 61_000, "HOST_READ")).await?;
    assert_eq!(server.keeps(6).await?, [6]);
    server.ends().await?;
    let records = kept(dir.path())?;
    assert_eq!(
        actions(&records),
        ["APPLY close", "APPLY move", "HOST_READ", "HOST_READ"]
    );
    assert_eq!(records[2].detail["count"], json!(3));
    assert_eq!(records[2].detail["client"], json!("laptop"));
    assert_eq!(records[3].detail["count"], json!(1));

    let mut server = Server::new(dir.path()).await?;
    server.says(&json!({ "reads": "full" })).await?;
    server.says(&done(7, 62_000, "HOST_READ")).await?;
    server.wrote(7).await?;
    Ok(())
}

#[tokio::test]
async fn a_line_that_is_no_good_is_counted_and_the_next_is_written() -> Tested {
    let dir = crate::test_support::private_tempdir();
    let mut server = Server::new(dir.path()).await?;
    let bad = |n| {
        let mut bad = done(n, 0, "APPLY close");
        bad["record"]["more"] = json!(true);
        bad
    };
    server.says(&bad(1)).await?;
    server.wrote(1).await?;
    // It is in the log before the server hears that it can forget the line.
    assert_eq!(actions(&kept(dir.path())?), ["unread"]);
    // What comes after such a number would seem to be old.
    server.says(&bad(u64::MAX)).await?;
    server.says(&json!("x".repeat(3 * LONGEST))).await?;
    server.says(&json!({ "what": 1 })).await?;
    let when = (THEN, THEN + 5000);
    let missing = json!({ "n": 2, "count": 40, "from": when.0, "to": when.1 });
    server.says(&json!({ "missing": missing })).await?;
    server.says(&done(3, 0, "APPLY move")).await?;
    server.wrote(3).await?;
    server.ends().await?;
    let records = kept(dir.path())?;
    let (unread, rest): (Vec<_>, Vec<_>) =
        records.into_iter().partition(|one| one.action == "unread");
    let count: Option<u64> = unread.iter().map(|one| one.detail["count"].as_u64()).sum();
    assert_eq!(count, Some(4));
    assert_eq!(actions(&rest), ["missing", "APPLY move"]);
    assert_eq!(rest[0].detail["count"], json!(40));
    assert_eq!(rest[0].detail["last_ts"], json!("2026-01-01T00:00:05.000Z"));
    Ok(())
}

#[tokio::test]
async fn when_its_server_is_gone_it_writes_what_it_has() -> Tested {
    let dir = crate::test_support::private_tempdir();
    let mut server = Server::new(dir.path()).await?;
    server.says(&done(1, 0, "HOST_READ")).await?;
    drop((server.to, server.from));
    tokio::time::timeout(SOON, server.log).await???;
    assert_eq!(actions(&kept(dir.path())?), ["HOST_READ"]);
    Ok(())
}

#[tokio::test]
async fn it_says_why_it_can_not_write() -> Tested {
    let dir = crate::test_support::private_tempdir();
    let file = dir.path().join("file");
    std::fs::write(&file, "")?;
    let mut server = Server::new(&file.join("audit")).await?;
    assert!(server.hears().await?["failed"].is_string());
    assert!(tokio::time::timeout(SOON, server.log).await??.is_err());
    Ok(())
}

#[derive(Debug, serde::Deserialize)]
struct Example {
    then: String,
    line: String,
}

/// The server's tests read the same files.
#[test]
fn each_example_is_read_as_it_says() -> Tested {
    for example in include_str!("../../../words/to-log.jsonl").lines() {
        let example: Example = serde_json::from_str(example)?;
        let read = serde_json::from_str::<ToLog>(&example.line);
        assert_eq!(
            read.is_ok(),
            example.then == "taken",
            "{read:?}: {example:?}"
        );
    }
    for example in include_str!("../../../words/from-log.jsonl").lines() {
        let example: Example = serde_json::from_str(example)?;
        let read = serde_json::from_str::<FromLog>(&example.line);
        assert_eq!(
            read.is_ok(),
            example.then == "taken",
            "{read:?}: {example:?}"
        );
        if let Ok(said) = read {
            let line: Value = serde_json::from_str(&example.line)?;
            assert_eq!(serde_json::to_value(said)?, line);
        }
    }
    Ok(())
}
