//! Frozen work stores: what an already-released keeper left on disk.
//!
//! The newest fixture of the [`history`] must be what this image writes for
//! it, byte for byte. Every fixture, old or new, must open with nothing
//! lost, read back as what happened, and answer a retry of each operation it
//! recorded. `phux_frozen::sqlite` says how to freeze a change.
//!
//! The optional `decision-inbox` table is left out: no release enables it.

use std::path::Path;

use phux_frozen::{fields, sqlite};
use serde_json::Value;

use crate::Store;
use crate::coord::{Claim, ClaimFilter, ClaimOutcome, Mail, TakeClaim};

mod history;
use history::{MAIL, TASKS, inbox, messages, released, tick, wait, written};

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Run `check` on a copy of every fixture of `format`.
fn each(name: &str, check: fn(&Path, &mut Store) -> Outcome) -> Outcome {
    let format = sqlite::Store::new(name);
    for fixture in format.fixtures()? {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("work-v1.sqlite");
        fixture.restore(&path)?;
        let mut store = Store::open(&path)?;
        format.keeps(&fixture, &released(&path)?)?;
        check(&path, &mut store).map_err(|error| format!("{name}/{}: {error}", fixture.name))?;
    }
    Ok(())
}

#[test]
fn this_image_writes_the_newest_frozen_stores() -> Outcome {
    sqlite::Store::new(MAIL.format).is_newest(&written(&MAIL)?, MAIL.unwritten)
}

/// A field added to a stored type does not compile here until it is listed,
/// and then fails until the newest fixture fills it.
#[test]
fn the_newest_frozen_stores_fill_every_stored_field() -> Outcome {
    let mail = [
        fields!(
            "operation.result_json",
            Mail {
                id,
                thread,
                from,
                to,
                body,
                created_at,
                read_at,
                acked_at,
            }
        ),
        fields!(
            "event.json",
            Claim {
                path,
                holder,
                exclusive,
                fence,
                note,
                expires_at,
            }
        ),
    ];
    sqlite::Store::new(MAIL.format).fills(&mail, MAIL.unwritten)
}

/// Nothing writes tasks any more, so their fixtures stay as they are.
#[test]
fn every_released_task_reads_back() -> Outcome {
    each(TASKS, |path, store| {
        let before = released(path)?;
        let tasks = crate::old_tasks(path)?;
        let seen: Vec<_> = tasks
            .iter()
            .map(|task| (task.state.as_str(), task.archived))
            .collect();
        assert_eq!(
            seen,
            [
                ("done", false),
                ("working", false),
                ("queued", false),
                ("needs_you", false),
                ("done_unchecked", false),
                ("failed", true),
                ("todo", false),
            ]
        );
        assert_eq!(tasks[5].title, "It's task 6");
        assert_eq!(tasks[6].description, "Two\nlines");
        assert_eq!((&*tasks[6].alias, &*tasks[6].repo), ("phux/7", "phux"));
        assert_eq!(tasks[0].updated_at, tick(2));
        store.send_mail(&messages()?[0])?;
        assert_eq!(crate::old_tasks(path)?, tasks, "mail leaves them alone");
        assert_ne!(released(path)?, before);
        Ok(())
    })
}

#[test]
fn every_released_message_and_claim_reads_back() -> Outcome {
    each(MAIL.format, |path, store| {
        let before = released(path)?;
        for message in messages()? {
            let again = store.send_mail(&message)?;
            assert!(again.idempotent_replay, "{}", message.body);
            assert_eq!(again.mail.body, message.body);
        }
        assert_eq!(released(path)?, before, "a retry is answered, not repeated");

        let mut bodies = |reader: &str, all| -> Outcome<Vec<String>> {
            let mail = store.read_mail(&inbox(reader, all))?;
            Ok(mail.into_iter().map(|mail| mail.body).collect())
        };
        assert_eq!(bodies("@7", false)?, ["Built."]);
        assert_eq!(bodies("@8", false)?, ["Taken.", "Reserved.", "Waiting."]);
        assert!(bodies("alex", false)?.is_empty(), "read");

        let acked = store.read_mail(&inbox("mini/@3", true))?.remove(0);
        assert_eq!(acked.to, ["pi@7", "alex", "mini/pi@3"]);
        assert_eq!(acked.created_at, tick(0));
        assert_eq!(acked.read_at, Some(tick(2)));
        assert_eq!(acked.acked_at, Some(tick(3)));
        let read = store.read_mail(&inbox("alex", true))?.remove(0);
        assert_eq!((read.read_at, read.acked_at), (Some(tick(1)), None));
        let taken = store.take_mail(&wait("@8"))?;
        assert_eq!(taken[0].body, "Waiting.", "not one taken or reserved");
        claims_read_back(store)
    })
}

/// Rewrite every stored request in key order, or in reverse key order.
fn reorder_requests(store: &Store, reverse: bool) -> Outcome {
    let requests: Vec<(i64, String)> = store
        .conn
        .prepare("SELECT rowid, digest FROM operation")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (rowid, request) in requests {
        let request = reordered(serde_json::from_str(&request)?, reverse);
        store.conn.execute(
            "UPDATE operation SET digest = ?1 WHERE rowid = ?2",
            rusqlite::params![request.to_string(), rowid],
        )?;
    }
    Ok(())
}

fn reordered(value: Value, reverse: bool) -> Value {
    let Value::Object(fields) = value else {
        return value;
    };
    let mut fields: Vec<_> = fields.into_iter().collect();
    fields.sort_by(|(a, _), (b, _)| if reverse { b.cmp(a) } else { a.cmp(b) });
    fields
        .into_iter()
        .map(|(key, value)| (key, reordered(value, reverse)))
        .collect()
}

/// A build orders the keys of a stored request as its `serde_json` does. A
/// retry is the same request in any order, and another request in none.
#[test]
fn a_retry_is_recognized_in_any_key_order() -> Outcome {
    each(MAIL.format, |_, store| {
        for reverse in [false, true] {
            reorder_requests(store, reverse)?;
            for message in messages()? {
                assert!(store.send_mail(&message)?.idempotent_replay);
            }
        }
        Ok(())
    })
}

fn claims_read_back(store: &mut Store) -> Outcome {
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
