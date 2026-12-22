//! A create whose answer never reaches the window still has its session
//! ended: it is on record from the moment it is submitted.

use super::super::pending::{PREF, Pending, SETTLED, Swept, sweep};
use super::super::reap::Made;
use super::reaped::{authority, ephemeral};
use super::*;

fn pending(name: &str, at: u64) -> Pending {
    Pending {
        authority: authority(1).to_string(),
        name: name.to_owned(),
        operation: [7; 16],
        at,
    }
}

fn recorded(desk: &Desk) -> Vec<Pending> {
    crate::prefs_value::get(&desk.prefs, PREF).unwrap_or_default()
}

/// Every record is as old as a create no window still waits for.
fn age(desk: &mut Desk) {
    let old: Vec<Pending> = (recorded(desk).into_iter())
        .map(|record| Pending {
            at: super::super::pending::now() - u64::from(SETTLED),
            ..record
        })
        .collect();
    assert!(desk.prefs.set(PREF, &old).is_ok());
}

/// [`fixture`] on a server whose authority the window knows.
fn keyed() -> (Arc<Client>, Desk) {
    let (client, mut desk) = fixture();
    if let Some(topology) = &mut desk.connection.topology {
        topology.authority = Some(authority(1));
    }
    (client, desk)
}

#[test]
fn an_old_create_s_session_is_ended_and_a_young_one_is_left_to_its_window() {
    let mut topology = crate::desk::topology(
        vec![
            ephemeral(1, "tui", 0x91),
            ephemeral(2, "tui-2", 0x92),
            // Kept by someone since: no longer one that ends by itself.
            crate::test_support::server::session(3, "tui-3", 0x93),
            ephemeral(5, "tui-5", 0x95),
        ],
        Vec::new(),
    );
    topology.authority = Some(authority(1));
    let now = 1_000;
    let old = now - u64::from(SETTLED);
    let elsewhere = Pending {
        authority: authority(2).to_string(),
        ..pending("tui", old)
    };
    let created = [
        pending("tui", old),
        // Its window may still be waiting for the answer.
        pending("tui-2", now - 1),
        pending("tui-3", old),
        // Made nothing: no session has the name.
        pending("tui-4", old),
        // Answered since: on record by key, and judged there.
        pending("tui-5", old),
        elsewhere.clone(),
    ];
    let by_key = [Made {
        authority: authority(1).to_string(),
        session: key(0x95),
        owner: String::new(),
    }];
    let swept = sweep(&created, &by_key, &topology, now);
    let expected = Swept {
        end: vec![key(0x91)],
        keep: vec![pending("tui", old), pending("tui-2", now - 1), elsewhere],
        young: true,
    };
    assert_eq!(swept, expected);
}

#[test]
fn a_record_too_old_to_trust_is_dropped_and_ends_nothing() {
    // After long enough the name is all that ties the record to a
    // session, and another install may have made one of that name.
    let mut topology = crate::desk::topology(vec![ephemeral(1, "tui", 0x91)], Vec::new());
    topology.authority = Some(authority(1));
    let now = 100_000;
    let swept = sweep(&[pending("tui", now - 3_600)], &[], &topology, now);
    assert_eq!(swept, Swept::default());
}

#[test]
fn a_create_is_on_record_until_it_is_answered() {
    let (client, mut desk) = fixture();
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    let names: Vec<String> = (recorded(&desk).into_iter())
        .map(|record| record.name)
        .collect();
    assert_eq!(names, ["tui-2"]);
    assert!(commit(&client, &mut desk, operation, 0x96));
    assert_eq!(recorded(&desk), [], "it has a key now");
    super::reap::release(key(0x96));
    desk.forget_bare_made(key(0x96));
}

#[test]
fn a_window_closed_during_the_create_still_has_its_session_ended() {
    let (client, mut desk) = keyed();
    desk.switch_bare();
    // The window closes; its create commits with nobody to hear it.
    assert!(desk.drop_bare());
    assert_eq!(recorded(&desk).len(), 1, "still on record");
    let _ = sent(&client);

    // A later connection lists the session it made.
    list_made(&mut desk, 0x97);
    desk.connection.view_epoch += 1;
    desk.settle_bare(&client);
    assert!(killed(&client).is_empty(), "too young to judge");
    let Some(again) = desk.features.scenes.bare.reap_at else {
        panic!("looked at again once it has settled")
    };

    age(&mut desk);
    desk.clock = again;
    desk.settle_bare(&client);
    assert_eq!(killed(&client), [key(0x97)], "ended by key");
    assert_eq!(desk.features.scenes.bare.reap_at, None);

    // Seen gone, it leaves no record.
    end_session(&mut desk, 4);
    desk.connection.view_epoch += 1;
    desk.settle_bare(&client);
    assert_eq!(recorded(&desk), []);
}

#[test]
fn a_create_whose_outcome_is_unknown_is_looked_for_and_ended() {
    let (client, mut desk) = keyed();
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    let _ = sent(&client);
    let lost = OrgOutcome::Unknown {
        reason: "receipt lost".to_owned(),
    };
    assert!(desk.session_creation_outcome(&client, operation, &lost));
    assert_eq!(desk.bare, None);
    assert_eq!(recorded(&desk).len(), 1, "it may have made a session");
    let Some(again) = desk.features.scenes.bare.reap_at else {
        panic!("a second look is due")
    };

    // It had: the same connection finds it once the create has settled.
    list_made(&mut desk, 0x98);
    age(&mut desk);
    desk.clock = again;
    desk.settle_bare(&client);
    assert_eq!(killed(&client), [key(0x98)]);

    // And an answer that comes after all ends it by key too.
    assert!(commit(&client, &mut desk, operation, 0x98));
    assert_eq!(killed(&client), [key(0x98)]);
    assert_eq!(recorded(&desk), []);
    desk.forget_bare_made(key(0x98));
}

#[test]
fn a_refused_create_leaves_no_record() {
    let (client, mut desk) = fixture();
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    let lost = OrgOutcome::NotSent {
        reason: "closed".to_owned(),
    };
    assert!(desk.session_creation_outcome(&client, operation, &lost));
    assert_eq!(recorded(&desk), []);
}
