//! Frozen work stores: what an already-released keeper left on disk.
//!
//! [`written`] runs a fixed history through the store and dumps it with
//! the random ids, clock times and expiries replaced, so the newest fixture
//! must be what this image writes, byte for byte. The other tests read that
//! fixture as a new image would. `phux_frozen::sqlite` says how to freeze a
//! change.
//!
//! The optional `decision-inbox` table is left out: no release enables it.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;

use phux_frozen::sqlite::{self, dump};
use phux_protocol::api::ExecutionRef;
use phux_protocol::ids::AuthorityId;

use rusqlite::Connection;

use crate::coord::{
    AckMail, ClaimFilter, ClaimOutcome, ReadMail, ReleaseClaim, RenewClaim, SendMail, TakeClaim,
    WaitMail,
};
use crate::start::{StartBinding, StartRequest};
use crate::{
    AddObjective, Alias, EditObjective, ListFilter, ObjectiveState, OperationId, RaiseSignal,
    RevisionEdit, SignalKind, StateEdit, Store,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// One store's tables, frozen as two histories to keep each file readable.
const TASKS: History = History {
    format: "work-store-tasks",
    run: objectives,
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
const MAIL: History = History {
    format: "work-store-mail",
    run: messages_and_claims,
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

struct History {
    format: &'static str,
    run: fn(&mut Store) -> Outcome,
    unwritten: &'static [&'static str],
}

const AUTHORITY: &str = "aebagbafaydqqcikbmga2dqpca";
const NOON: &str = "2026-12-22T12:00:00Z";
/// Past, and far enough ahead that a read in this century finds it live.
const EXPIRED: i64 = 1_700_000_000;
const LIVE: i64 = 4_102_444_800;
/// Every operation id [`op`] makes starts with this, and no minted id does.
const OPERATION: &str = "0f0000000000000000000000000000";

fn op(n: u8) -> Outcome<OperationId> {
    Ok(OperationId::parse(&format!("{OPERATION}{n:02x}"))?)
}

fn alias(number: u64) -> Alias {
    Alias {
        repo: "phux".to_owned(),
        number,
    }
}

fn start(number: u64, launched: bool, operation: u8) -> Outcome<StartRequest> {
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

fn mail(from: &str, to: &[&str], body: &str, operation: u8) -> Outcome<SendMail> {
    Ok(SendMail {
        thread: "release-1".to_owned(),
        from: from.to_owned(),
        to: to.iter().map(|to| (*to).to_owned()).collect(),
        body: body.to_owned(),
        operation_id: op(operation)?,
    })
}

fn wait(reader: &str) -> WaitMail {
    WaitMail {
        reader: reader.to_owned(),
        timeout_ms: 0,
        limit: 1,
    }
}

fn inbox(reader: &str, all: bool) -> ReadMail {
    ReadMail {
        reader: reader.to_owned(),
        thread: None,
        all,
        mark_read: false,
        limit: 0,
    }
}

/// Tasks in every state, with a finished, a running and a queued run.
fn objectives(store: &mut Store) -> Outcome {
    let state = |number, state, revision, operation| -> Outcome<StateEdit> {
        Ok(StateEdit {
            alias: alias(number),
            state,
            expected_revision: revision,
            operation_id: op(operation)?,
            actor: "keeper".to_owned(),
            event_kind: None,
        })
    };
    for number in 1..=7 {
        store.add(AddObjective {
            repo: "phux".to_owned(),
            title: format!("It's task {number}"),
            description: String::new(),
            operation_id: op(number)?,
            actor: "phux-tui".to_owned(),
        })?;
    }
    store.commit_start(start(1, true, 11)?)?;
    store.record_state(state(1, ObjectiveState::Done, 2, 12)?)?;
    store.commit_start(start(2, true, 13)?)?;
    store.commit_start(start(3, false, 14)?)?;
    store.raise_signal(RaiseSignal {
        alias: alias(4),
        kind: SignalKind::CredentialLost,
        body: "the grant is gone".to_owned(),
        expected_revision: 1,
        operation_id: op(15)?,
        actor: "keeper".to_owned(),
    })?;
    store.record_state(state(5, ObjectiveState::DoneUnchecked, 1, 16)?)?;
    store.record_state(state(6, ObjectiveState::Failed, 1, 17)?)?;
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
    // Two of the seven identical creations are enough.
    store.conn.execute_batch(
        "DELETE FROM operation WHERE kind = 'add' AND objective_id IN
             (SELECT id FROM objective WHERE alias_number > 2);
         DELETE FROM event WHERE kind = 'objective_created' AND seq > 2;",
    )?;
    Ok(())
}

fn messages_and_claims(store: &mut Store) -> Outcome {
    messages(store)?;
    claims(store)
}

/// Mail unread, read, acknowledged, taken, and reserved for a harness.
fn messages(store: &mut Store) -> Outcome {
    let first = store.send_mail(&mail("ci", &["pi@7", "alex", "mini/pi@3"], "Built.", 21)?)?;
    store.read_mail(&ReadMail {
        mark_read: true,
        ..inbox("alex", false)
    })?;
    store.ack_mail(&AckMail {
        reader: "mini/@3".to_owned(),
        id: first.mail.id,
    })?;
    store.send_mail(&mail("pi@7", &["omp@8"], "Taken.", 22)?)?;
    store.take_mail(&wait("@8"))?;
    store.send_mail(&mail("alex", &["omp@8"], "Reserved.", 23)?)?;
    store.take_mail_with_receipt(&wait("@8"), Some(op(24)?))?;
    store.send_mail(&mail("hub/pi@7", &["@8"], "Waiting.", 25)?)?;
    Ok(())
}

/// Claims live and expired, shared and exclusive, renewed and released.
fn claims(store: &mut Store) -> Outcome {
    for (holder, paths, exclusive) in [
        ("omp@8", &["/home/u/expired"][..], true),
        ("pi@7", &["/home/u/proj/a", "/home/u/proj/b"][..], false),
        ("mini/pi@3", &["/home/u/alone"][..], true),
        ("alex", &["/home/u/released"][..], true),
    ] {
        store.take_claim(&TakeClaim {
            holder: holder.to_owned(),
            paths: paths.iter().map(|path| (*path).to_owned()).collect(),
            exclusive,
            ttl_secs: 3600,
            note: "refactor".to_owned(),
        })?;
    }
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
fn written(history: &History) -> Outcome<String> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("work-v1.sqlite");
    let mut store = Store::open(&path)?;
    (history.run)(&mut store)?;
    drop(store);
    let conn = Connection::open(&path)?;
    conn.execute_batch(&format!(
        "UPDATE mail_lease SET expires_at = {LIVE};
         UPDATE claim SET expires_at = iif(path = '/home/u/expired', {EXPIRED}, {LIVE});"
    ))?;
    drop(conn);
    Ok(settled(&released(&path)?))
}

/// Dump the tables a release has.
fn released(path: &std::path::Path) -> Outcome<String> {
    Connection::open(path)?.execute_batch("DROP TABLE IF EXISTS decision_event")?;
    dump(path)
}

/// `sql` with its minted ids numbered in order, and its times fixed.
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
    let times: Vec<&str> = (0..sql.len())
        .filter_map(|at| clock(sql.get(at..)?))
        .collect();
    for time in times {
        out = out.replace(time, NOON);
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

/// The time `text` starts with, such as [`NOON`].
fn clock(text: &str) -> Option<&str> {
    let time = text.get(..NOON.len())?;
    let shape = |text: &str| text.replace(|c: char| c.is_ascii_digit(), "0");
    (shape(time) == shape(NOON)).then_some(time)
}

/// The newest store of `history`, as a released keeper left it.
fn stored(history: &History) -> Outcome<(tempfile::TempDir, PathBuf)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("work-v1.sqlite");
    let newest = sqlite::Store::new(history.format)
        .fixtures()?
        .pop()
        .ok_or("none")?;
    newest.restore(&path)?;
    Ok((dir, path))
}

#[test]
fn this_image_writes_the_newest_frozen_store() -> Outcome {
    for history in [TASKS, MAIL] {
        sqlite::Store::new(history.format).is_newest(&written(&history)?, history.unwritten)?;
    }
    Ok(())
}

#[test]
fn opening_a_released_store_keeps_every_row() -> Outcome {
    for history in [TASKS, MAIL] {
        let format = sqlite::Store::new(history.format);
        for fixture in format.fixtures()? {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("work-v1.sqlite");
            fixture.restore(&path)?;
            drop(Store::open(&path)?);
            format.keeps(&fixture, &released(&path)?)?;
        }
    }
    Ok(())
}

#[test]
fn released_tasks_and_runs_read_back() -> Outcome {
    let (_dir, path) = stored(&TASKS)?;
    let mut store = Store::open(&path)?;
    let list = |archived| {
        store.list(&ListFilter {
            repo: None,
            archived,
        })
    };
    let states: Vec<_> = list(false)?.into_iter().map(|task| task.state).collect();
    assert_eq!(
        states,
        [
            ObjectiveState::Done,
            ObjectiveState::Working,
            ObjectiveState::Queued,
            ObjectiveState::NeedsYou,
            ObjectiveState::DoneUnchecked,
            ObjectiveState::Todo,
        ]
    );
    let archived = list(true)?;
    assert_eq!((archived.len(), archived[0].revision), (1, 3));
    assert_eq!(archived[0].title, "It's task 6");
    assert_eq!(store.show(&alias(7))?.description, "Two\nlines");
    assert_eq!(store.signals(&alias(4))?[0].body, "the grant is gone");

    let runs = store.open_runs()?;
    let running = start(2, true, 13)?;
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].alias, alias(2));
    assert_eq!(
        runs[0].execution,
        running.launch.as_ref().and_then(|b| b.execution.clone())
    );
    assert_eq!(runs[0].terminal_id.as_deref(), Some("7"));
    assert_eq!((&runs[1].alias, &runs[1].execution), (&alias(3), &None));
    assert_eq!(runs[1].repo_root, "/home/u/proj");
    assert_eq!(runs[1].authority, AuthorityId::parse(AUTHORITY));

    let again = store.commit_start(running.clone())?;
    assert!(again.idempotent_replay, "a retry is answered, not repeated");
    assert_eq!(again.binding, running.launch);
    Ok(())
}

#[test]
fn released_mail_and_claims_read_back() -> Outcome {
    let (_dir, path) = stored(&MAIL)?;
    let mut store = Store::open(&path)?;
    let mut bodies = |reader: &str, all| -> Outcome<Vec<String>> {
        let mail = store.read_mail(&inbox(reader, all))?;
        Ok(mail.into_iter().map(|mail| mail.body).collect())
    };
    assert_eq!(bodies("@7", false)?, ["Built."]);
    assert_eq!(bodies("@8", false)?, ["Taken.", "Reserved.", "Waiting."]);
    assert!(bodies("alex", false)?.is_empty(), "read");
    assert_eq!(bodies("alex", true)?, ["Built."]);

    let acked = store.read_mail(&inbox("mini/@3", true))?.remove(0);
    assert_eq!(acked.acked_at.as_deref(), Some(NOON));
    assert_eq!(acked.to, ["pi@7", "alex", "mini/pi@3"]);
    let read = store.read_mail(&inbox("alex", true))?.remove(0);
    assert_eq!((read.read_at.as_deref(), read.acked_at), (Some(NOON), None));
    let taken = store.take_mail(&wait("@8"))?;
    assert_eq!(
        taken[0].body, "Waiting.",
        "not one already taken or reserved"
    );
    assert!(
        store
            .send_mail(&mail("alex", &["omp@8"], "Reserved.", 23)?)?
            .idempotent_replay
    );

    let live = store.claims(&ClaimFilter::default())?;
    let held: Vec<_> = live
        .iter()
        .map(|claim| (claim.path.as_str(), claim.exclusive, claim.fence))
        .collect();
    assert_eq!(
        held,
        [
            ("/home/u/alone", true, 3),
            ("/home/u/proj/a", false, 2),
            ("/home/u/proj/b", false, 2),
        ]
    );
    let next = store.take_claim(&TakeClaim {
        holder: "@9".to_owned(),
        paths: vec!["/home/u/expired".to_owned()],
        exclusive: true,
        ttl_secs: 60,
        note: String::new(),
    })?;
    let ClaimOutcome::Granted(granted) = next else {
        return Err("an expired claim still blocks".into());
    };
    assert_eq!(granted[0].fence, 5, "fences go on from the stored one");
    Ok(())
}
