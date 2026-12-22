//! A bare session this app made and never ended is ended on connect; one
//! it did not make is left alone, whatever it is called.

use phux_client_runtime::control::SessionDescriptor;

use super::super::reap::{Made, release, sweep};
use super::*;

pub(super) fn ephemeral(id: u32, name: &str, made: u8) -> SessionDescriptor {
    SessionDescriptor {
        lifetime: Some(SessionLifetime::Ephemeral),
        ..crate::test_support::server::session(id, name, made)
    }
}

pub(super) fn authority(n: u8) -> AuthorityId {
    let Some(authority) = AuthorityId::new([n; 16]) else {
        panic!("a nonzero authority")
    };
    authority
}

fn record(authority_of: u8, made: u8) -> Made {
    Made {
        authority: authority(authority_of).to_string(),
        session: key(made),
        owner: String::new(),
    }
}

#[test]
fn only_recorded_ephemeral_sessions_nobody_is_in_are_leftovers() {
    let mut topology = crate::desk::topology(
        vec![
            ephemeral(1, "tui", 0x61),
            // Somebody else's: also ephemeral, also called `tui`.
            ephemeral(2, "tui-2", 0x62),
            ephemeral(3, "tui-3", 0x63),
            // Recorded, but kept by someone since: no longer ours to end.
            crate::test_support::server::session(4, "tui-4", 0x64),
        ],
        Vec::new(),
    );
    topology.authority = Some(authority(1));
    let made = [
        record(1, 0x61),
        record(1, 0x63),
        record(1, 0x64),
        // Ended since, on this server and on another.
        record(1, 0x65),
        record(2, 0x66),
    ];
    let in_a_window = |record: &Made| record.session == key(0x63);
    let (end, keep) = sweep(&made, &topology, in_a_window);
    assert_eq!(end, [key(0x61)], "never the unrecorded `tui-2`");
    assert_eq!(keep, [record(1, 0x61), record(1, 0x63), record(2, 0x66)]);
}

#[test]
fn a_leftover_is_ended_on_connect_and_an_unrelated_tui_is_left_alone() {
    let (client, mut desk) = fixture();
    // An earlier run made session 3 for its terminal UI and never ended
    // it; session 2 is somebody's own ephemeral session named `tui`.
    if let Some(topology) = &mut desk.connection.topology {
        topology.authority = Some(authority(1));
        topology.sessions[1] = ephemeral(2, "tui", 0x72);
        topology.sessions[2] = ephemeral(3, "tui-2", 0x73);
    }
    desk.claim_bare(key(0x73));
    release(key(0x73));
    let _ = sent(&client);

    desk.settle_bare(&client);
    assert_eq!(killed(&client), [key(0x73)]);
    // Once a connection, not once a poll.
    desk.settle_bare(&client);
    assert!(killed(&client).is_empty());

    // The next connection sees it gone and forgets it.
    end_session(&mut desk, 3);
    desk.connection.view_epoch += 1;
    desk.settle_bare(&client);
    assert!(killed(&client).is_empty());
    let kept: Vec<Made> = crate::prefs_value::get(&desk.prefs, "bare_sessions").unwrap_or_default();
    assert_eq!(kept, []);
}

#[test]
fn a_session_a_window_is_in_is_never_a_leftover() {
    let (client, mut desk) = inside();
    if let Some(topology) = &mut desk.connection.topology {
        topology.authority = Some(authority(1));
        topology.sessions[1] = ephemeral(2, "tui", 0x74);
    }
    if let Some(bare) = &mut desk.bare {
        bare.key = Some(key(0x74));
    }
    desk.claim_bare(key(0x74));
    desk.settle_bare(&client);
    assert!(killed(&client).is_empty());
    assert_eq!(state(&desk), Some(State::Shown));
    release(key(0x74));
}

#[test]
fn a_finished_round_trip_leaves_no_record() {
    let (client, mut desk) = inside();
    if let Some(bare) = &mut desk.bare {
        bare.key = Some(key(0x75));
    }
    if let Some(topology) = &mut desk.connection.topology {
        topology.sessions[1] = ephemeral(2, "tui", 0x75);
    }
    desk.claim_bare(key(0x75));
    desk.switch_bare();
    end_session(&mut desk, 2);
    desk.settle_bare(&client);
    show(&mut desk, 1);
    desk.settle_bare(&client);
    assert_eq!(desk.bare, None);
    let kept: Vec<Made> = crate::prefs_value::get(&desk.prefs, "bare_sessions").unwrap_or_default();
    assert_eq!(kept, []);
}
