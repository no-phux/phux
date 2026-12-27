//! The fixed history the frozen mail stores hold, and how it is written.
//!
//! After each step every new clock time becomes that step's [`tick`], so a
//! row shows which step wrote each of its times.

use std::collections::BTreeMap;
use std::path::Path;

use phux_frozen::sqlite::dump;
use rusqlite::Connection;

use super::Outcome;
use crate::coord::{AckMail, ReadMail, ReleaseClaim, RenewClaim, SendMail, TakeClaim, WaitMail};
use crate::{OperationId, Store};

/// What happened to a store, step by step.
pub(super) struct History {
    pub(super) format: &'static str,
    pub(super) steps: &'static [Step],
    /// Paths this history leaves empty.
    pub(super) unwritten: &'static [&'static str],
}

type Step = fn(&mut Store) -> Outcome;

/// Tasks as phux 1.x kept them, in every state.
pub(super) const TASKS: &str = "work-store-tasks";

/// Mail unread, read, acknowledged, taken, and reserved for a harness;
/// claims live and expired, shared and exclusive, renewed and released.
pub(super) const MAIL: History = History {
    format: "work-store-mail",
    steps: &[
        |store| send(store, 0),
        |store| mark_read(store, "alex"),
        |store| mark_read(store, "mini/@3"),
        acknowledge,
        |store| send(store, 1),
        |store| take(store, None),
        |store| send(store, 2),
        |store| take(store, Some(op(24)?)),
        |store| send(store, 3),
        |store| claim(store, "omp@8", &["/home/u/expired"], true),
        |store| claim(store, "pi@7", &["/home/u/proj/a", "/home/u/proj/b"], false),
        |store| claim(store, "mini/pi@3", &["/home/u/alone"], true),
        |store| claim(store, "alex", &["/home/u/released"], true),
        renew_and_release,
    ],
    // The tables and columns of 1.x tasks, and the two times a message
    // just sent cannot have; the `mail` format freezes those filled.
    unwritten: &[
        "alias_counter",
        "binding",
        "event.json.acked_at",
        "event.json.read_at",
        "event.objective_id",
        "launch_intent",
        "objective",
        "operation.objective_id",
        "operation.result_json.acked_at",
        "operation.result_json.read_at",
        "run",
        "signal",
    ],
};

/// Past, and far enough ahead that a read in this century finds it live.
const EXPIRED: i64 = 1_700_000_000;
const LIVE: i64 = 4_102_444_800;
/// Every operation id [`op`] makes starts with this, and no minted id does.
const OPERATION: &str = "0f0000000000000000000000000000";
/// The year of every [`tick`].
const PAST: &str = "2001-";

/// The time step `step` of a history happened.
pub(super) fn tick(step: usize) -> String {
    format!("{PAST}02-03T04:05:{step:02}Z")
}

fn op(n: u8) -> Outcome<OperationId> {
    Ok(OperationId::parse(&format!("{OPERATION}{n:02x}"))?)
}

/// The messages [`MAIL`] sends, in order.
pub(super) fn messages() -> Outcome<[SendMail; 4]> {
    let mail = |from: &str, to: &[&str], body: &str, operation| -> Outcome<SendMail> {
        Ok(SendMail {
            thread: "release-1".to_owned(),
            from: from.to_owned(),
            to: to.iter().map(|to| (*to).to_owned()).collect(),
            body: body.to_owned(),
            operation_id: op(operation)?,
        })
    };
    Ok([
        mail("ci", &["pi@7", "alex", "mini/pi@3"], "Built.", 21)?,
        mail("pi@7", &["omp@8"], "Taken.", 22)?,
        mail("alex", &["omp@8"], "Reserved.", 23)?,
        mail("hub/pi@7", &["@8"], "Waiting.", 25)?,
    ])
}

fn send(store: &mut Store, index: usize) -> Outcome {
    store.send_mail(&messages()?[index])?;
    Ok(())
}

pub(super) fn wait(reader: &str) -> WaitMail {
    WaitMail {
        reader: reader.to_owned(),
        timeout_ms: 0,
        limit: 1,
    }
}

pub(super) fn inbox(reader: &str, all: bool) -> ReadMail {
    ReadMail {
        reader: reader.to_owned(),
        thread: None,
        all,
        mark_read: false,
        limit: 0,
    }
}

/// Take one message for `@8`, delivered at once or reserved by `receipt`.
fn take(store: &mut Store, receipt: Option<OperationId>) -> Outcome {
    store.take_mail_with_receipt(&wait("@8"), receipt)?;
    Ok(())
}

fn mark_read(store: &mut Store, reader: &str) -> Outcome {
    store.read_mail(&ReadMail {
        mark_read: true,
        ..inbox(reader, false)
    })?;
    Ok(())
}

fn acknowledge(store: &mut Store) -> Outcome {
    let id = store.read_mail(&inbox("mini/@3", true))?.remove(0).id;
    store.ack_mail(&AckMail {
        reader: "mini/@3".to_owned(),
        id,
    })?;
    Ok(())
}

fn claim(store: &mut Store, holder: &str, paths: &[&str], exclusive: bool) -> Outcome {
    store.take_claim(&TakeClaim {
        holder: holder.to_owned(),
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        exclusive,
        ttl_secs: 3600,
        note: "refactor".to_owned(),
    })?;
    Ok(())
}

fn renew_and_release(store: &mut Store) -> Outcome {
    store.renew_claim(&RenewClaim {
        holder: "@7".to_owned(),
        fence: 2,
        ttl_secs: 7200,
    })?;
    store.release_claim(&ReleaseClaim {
        holder: "alex".to_owned(),
        fence: 4,
    })?;
    Ok(())
}

/// What this image writes for `history`.
pub(super) fn written(history: &History) -> Outcome<String> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("work-v1.sqlite");
    let mut store = Store::open(&path)?;
    for (index, step) in history.steps.iter().enumerate() {
        step(&mut store)?;
        age(&store.conn, &tick(index))?;
    }
    store.conn.execute_batch(&format!(
        "UPDATE mail_lease SET expires_at = {LIVE};
         UPDATE claim SET expires_at = iif(path = '/home/u/expired', {EXPIRED}, {LIVE});"
    ))?;
    drop(store);
    Ok(settled(&released(&path)?))
}

/// Dump the tables a release has.
pub(super) fn released(path: &Path) -> Outcome<String> {
    Connection::open(path)?.execute_batch("DROP TABLE IF EXISTS decision_event")?;
    dump(path)
}

/// Replace every time the last step wrote with `tick`.
fn age(conn: &Connection, tick: &str) -> Outcome {
    let columns: Vec<(String, String)> = conn
        .prepare(
            "SELECT m.name, c.name FROM sqlite_master m, pragma_table_info(m.name) c
             WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite_%'",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (table, column) in columns {
        let texts: Vec<(i64, String)> = conn
            .prepare(&format!(
                "SELECT rowid, {column} FROM {table} WHERE typeof({column}) = 'text'"
            ))?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (rowid, text) in texts {
            let aged = (0..text.len())
                .filter_map(|at| fresh(text.get(at..)?))
                .fold(text.clone(), |aged, time| aged.replace(time, tick));
            if aged != text {
                let update = format!("UPDATE {table} SET {column} = ?1 WHERE rowid = ?2");
                conn.execute(&update, rusqlite::params![aged, rowid])?;
            }
        }
    }
    Ok(())
}

/// The clock time `text` starts with, unless it is already a [`tick`].
fn fresh(text: &str) -> Option<&str> {
    let pattern = tick(0);
    let time = text.get(..pattern.len())?;
    let shape = |text: &str| text.replace(|c: char| c.is_ascii_digit(), "0");
    (shape(time) == shape(&pattern) && !time.starts_with(PAST)).then_some(time)
}

/// `sql` with its minted ids numbered in order, and its expiries fixed.
fn settled(sql: &str) -> String {
    let mut out = sql.to_owned();
    let mut minted = BTreeMap::new();
    for blob in sql.split("X'").skip(1).filter_map(|rest| rest.get(..32)) {
        let next = minted.len() + 1;
        if !blob.to_ascii_lowercase().starts_with(OPERATION) {
            minted.entry(blob).or_insert(next);
        }
    }
    for (blob, number) in minted {
        let id = format!("{number:032x}");
        out = out.replace(blob, &id.to_ascii_uppercase());
        out = out.replace(&blob.to_ascii_lowercase(), &id);
    }
    let mut parts = out.split("\"expires_at\":");
    let mut fixed = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        fixed.push_str("\"expires_at\":");
        fixed.push_str(&LIVE.to_string());
        fixed.push_str(part.trim_start_matches(|c: char| c.is_ascii_digit()));
    }
    fixed
}
