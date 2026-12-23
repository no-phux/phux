//! The fixed histories the frozen work stores hold, and how one is written.
//!
//! After each step every new clock time becomes that step's [`tick`], so a
//! row shows which step wrote each of its times.

use std::collections::BTreeMap;
use std::path::Path;

use phux_frozen::sqlite::dump;
use phux_protocol::api::ExecutionRef;
use phux_protocol::ids::AuthorityId;
use rusqlite::Connection;

use super::Outcome;
use crate::coord::{AckMail, ReadMail, ReleaseClaim, RenewClaim, SendMail, TakeClaim, WaitMail};
use crate::start::{StartBinding, StartRequest};
use crate::{
    AddObjective, Alias, EditObjective, ObjectiveState, OperationId, RaiseSignal, RevisionEdit,
    SignalKind, StateEdit, Store,
};

/// One store's tables are frozen as two histories, so each file stays
/// readable.
pub(super) struct History {
    pub(super) format: &'static str,
    pub(super) steps: &'static [Step],
    /// Rows to drop at the end: repeats that prove nothing more.
    trim: &'static str,
    /// Paths this history leaves empty.
    pub(super) unwritten: &'static [&'static str],
}

type Step = fn(&mut Store) -> Outcome;

/// Tasks in every state, with a finished, a running and a queued run.
/// Every step after the first may be retried on a stored history.
pub(super) const TASKS: History = History {
    format: "work-store-tasks",
    steps: &[
        |store| (1..=7).try_for_each(|number| add(store, number)),
        |store| begin(store, 1, true, 11),
        |store| record(store, 1, ObjectiveState::Done, 2, 12),
        |store| begin(store, 2, true, 13),
        |store| begin(store, 3, false, 14),
        lose_credential,
        |store| record(store, 5, ObjectiveState::DoneUnchecked, 1, 16),
        |store| record(store, 6, ObjectiveState::Failed, 1, 17),
        archive_and_describe,
    ],
    trim: "DELETE FROM operation WHERE kind = 'add' AND objective_id IN
               (SELECT id FROM objective WHERE alias_number > 2);
           DELETE FROM event WHERE kind = 'objective_created' AND seq > 2;",
    // The other history's tables, and two columns nothing has ever written.
    unwritten: &[
        "binding.server_id",
        "claim",
        "claim_fence",
        "mail",
        "mail_delivery",
        "mail_injected",
        "mail_lease",
        "signal.resolved_at",
    ],
};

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
    trim: "",
    // The other history's tables and columns, and the two times a message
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

pub(super) const AUTHORITY: &str = "aebagbafaydqqcikbmga2dqpca";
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

pub(super) fn alias(number: u64) -> Alias {
    Alias {
        repo: "phux".to_owned(),
        number,
    }
}

fn add(store: &mut Store, number: u8) -> Outcome {
    store.add(AddObjective {
        repo: "phux".to_owned(),
        title: format!("It's task {number}"),
        description: String::new(),
        operation_id: op(number)?,
        actor: "phux-tui".to_owned(),
    })?;
    Ok(())
}

pub(super) fn start(number: u64, launched: bool, operation: u8) -> Outcome<StartRequest> {
    let worktree_path = format!("/home/u/proj-{number}");
    let branch = format!("mission/{number}-task");
    let resource = if number == 1 { "b" } else { "c" };
    let launch = launched.then(|| StartBinding {
        session_key: AUTHORITY.to_owned(),
        session: format!("{number}-task"),
        terminal_id: Some("7".to_owned()),
        execution: Some(ExecutionRef {
            authority: AUTHORITY.to_owned(),
            resource: format!("aebagbafaydqqcikbmga2dq{resource}ca"),
            activation: 1,
            instance: "ab".repeat(16),
        }),
        worktree_path: worktree_path.clone(),
        branch: branch.clone(),
        tab_title: format!("#{number} Task"),
    });
    Ok(StartRequest {
        alias: alias(number),
        agent_kind: "omp".to_owned(),
        model: "model-1".to_owned(),
        max_agents: 1,
        expected_revision: 1,
        operation_id: op(operation)?,
        actor: "phux-tui".to_owned(),
        worktree_path,
        branch,
        repo_root: "/home/u/proj".to_owned(),
        authority: AuthorityId::parse(AUTHORITY),
        launch,
    })
}

fn begin(store: &mut Store, number: u64, launched: bool, operation: u8) -> Outcome {
    store.commit_start(start(number, launched, operation)?)?;
    Ok(())
}

fn record(
    store: &mut Store,
    number: u64,
    state: ObjectiveState,
    revision: u64,
    operation: u8,
) -> Outcome {
    store.record_state(StateEdit {
        alias: alias(number),
        state,
        expected_revision: revision,
        operation_id: op(operation)?,
        actor: "keeper".to_owned(),
        event_kind: None,
    })?;
    Ok(())
}

fn lose_credential(store: &mut Store) -> Outcome {
    store.raise_signal(RaiseSignal {
        alias: alias(4),
        kind: SignalKind::CredentialLost,
        body: "the grant is gone".to_owned(),
        expected_revision: 1,
        operation_id: op(15)?,
        actor: "keeper".to_owned(),
    })?;
    Ok(())
}

fn archive_and_describe(store: &mut Store) -> Outcome {
    store.archive(RevisionEdit {
        alias: alias(6),
        expected_revision: 2,
        operation_id: op(18)?,
        actor: "phux-tui".to_owned(),
    })?;
    store.edit(EditObjective {
        alias: alias(7),
        title: None,
        description: Some("Two\nlines".to_owned()),
        expected_revision: 1,
        operation_id: op(19)?,
        actor: "phux-tui".to_owned(),
    })?;
    Ok(())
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
    store.conn.execute_batch(history.trim)?;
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
