//! Frozen work stores: what an already-released keeper left on disk.
//!
//! The newest fixture of each [`history`] must be what this image writes for
//! it, byte for byte. Every fixture, old or new, must open with nothing
//! lost, read back as what happened, and answer a retry of each operation it
//! recorded. `phux_frozen::sqlite` says how to freeze a change.
//!
//! The optional `decision-inbox` table is left out: no release enables it.

use std::error::Error;
use std::path::Path;

use phux_frozen::{fields, sqlite};
use phux_protocol::ids::AuthorityId;

use crate::coord::{Claim, ClaimFilter, ClaimOutcome, Mail, TakeClaim};
use crate::{ListFilter, Objective, ObjectiveState, Store};

mod history;
use history::{
    AUTHORITY, History, MAIL, TASKS, alias, inbox, messages, released, start, tick, wait, written,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Run `check` on a copy of every fixture of `history`.
fn each(history: &History, check: fn(&Path, &mut Store) -> Outcome) -> Outcome {
    let format = sqlite::Store::new(history.format);
    for fixture in format.fixtures()? {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("work-v1.sqlite");
        fixture.restore(&path)?;
        let mut store = Store::open(&path)?;
        format.keeps(&fixture, &released(&path)?)?;
        check(&path, &mut store)
            .map_err(|error| format!("{}/{}: {error}", history.format, fixture.name))?;
    }
    Ok(())
}

#[test]
fn this_image_writes_the_newest_frozen_stores() -> Outcome {
    for history in [TASKS, MAIL] {
        sqlite::Store::new(history.format).is_newest(&written(&history)?, history.unwritten)?;
    }
    Ok(())
}

/// A field added to a stored type does not compile here until it is listed,
/// and then fails until the newest fixture fills it.
#[test]
fn the_newest_frozen_stores_fill_every_stored_field() -> Outcome {
    let mut tasks = crate::start::frozen_fields().to_vec();
    tasks.push(fields!(
        "operation.result_json",
        Objective {
            id,
            alias,
            repo,
            title,
            description,
            state,
            revision,
            archived,
            created_at,
            updated_at,
        }
    ));
    sqlite::Store::new(TASKS.format).fills(&tasks, TASKS.unwritten)?;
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

#[test]
fn every_released_task_and_run_reads_back() -> Outcome {
    each(&TASKS, |path, store| {
        let list = |archived| {
            store.list(&ListFilter {
                repo: None,
                archived,
            })
        };
        let tasks = list(false)?;
        let states: Vec<_> = tasks.iter().map(|task| task.state).collect();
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
        assert_eq!(
            [&tasks[0].created_at, &tasks[0].updated_at],
            [&tick(0), &tick(2)]
        );
        let archived = list(true)?;
        assert_eq!((archived.len(), archived[0].revision), (1, 3));
        assert_eq!(archived[0].title, "It's task 6");
        assert_eq!(store.show(&alias(7))?.description, "Two\nlines");
        let signal = store.signals(&alias(4))?.remove(0);
        assert_eq!(
            [signal.body, signal.created_at],
            ["the grant is gone".to_owned(), tick(5)]
        );

        let runs = store.open_runs()?;
        let running = start(2, true, 13)?;
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].alias, alias(2));
        let execution = running.launch.as_ref().and_then(|b| b.execution.clone());
        assert_eq!(runs[0].execution, execution);
        assert_eq!(runs[0].terminal_id.as_deref(), Some("7"));
        assert_eq!((&runs[1].alias, &runs[1].execution), (&alias(3), &None));
        assert_eq!(runs[1].repo_root, "/home/u/proj");
        assert_eq!(runs[1].authority, AuthorityId::parse(AUTHORITY));

        let before = released(path)?;
        for retry in &TASKS.steps[1..] {
            retry(store)?;
        }
        assert_eq!(released(path)?, before, "a retry is answered, not repeated");
        let again = store.commit_start(running.clone())?;
        assert_eq!(again.binding, running.launch);
        Ok(())
    })
}

#[test]
fn every_released_message_and_claim_reads_back() -> Outcome {
    each(&MAIL, |path, store| {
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
