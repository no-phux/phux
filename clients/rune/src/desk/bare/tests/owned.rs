//! A session another running app is showing is not a leftover: only its
//! own process, or nobody once that process is gone, ends it.

use super::super::owner;
use super::super::reap::{Made, in_use, release};
use super::reaped::{authority, ephemeral};
use super::*;

fn scratch() -> tempfile::TempDir {
    let Ok(dir) = tempfile::TempDir::new() else {
        panic!("a scratch directory")
    };
    dir
}

/// Whether `owner`'s mark comes unheld. Not at once in a test: a child
/// another test is starting holds every open file of this process until
/// it runs its own program.
fn gone(dir: &std::path::Path, owner: &str) -> bool {
    let wait = std::time::Duration::from_millis(5);
    (0..400).any(|_| {
        let gone = !owner::alive(dir, owner);
        if !gone {
            std::thread::sleep(wait);
        }
        gone
    })
}

fn record(made: u8, owner: &str) -> Made {
    Made {
        authority: authority(1).to_string(),
        session: key(made),
        owner: owner.to_owned(),
    }
}

#[test]
fn a_mark_tells_a_running_process_from_one_that_is_gone() {
    let dir = scratch();
    assert!(!owner::alive(dir.path(), "4242-7"), "never ran here");
    let held = owner::hold(dir.path(), "4242-7");
    assert!(held.is_some());
    assert!(owner::alive(dir.path(), "4242-7"));
    assert!(!owner::alive(dir.path(), "4242-8"), "another process");
    // However it ends, the system drops its lock.
    drop(held);
    assert!(gone(dir.path(), "4242-7"));
    // A name from the file is a path: only one this app writes is used.
    assert!(owner::hold(dir.path(), "../escape").is_none());
    assert!(!owner::alive(dir.path(), ""));
}

#[test]
fn another_process_s_session_is_in_use_while_that_process_runs() {
    let dir = scratch();
    let theirs = record(0x81, "4242-7");
    let held = owner::hold(dir.path(), "4242-7");
    assert!(in_use(Some(dir.path()), &theirs));
    drop(held);
    assert!(gone(dir.path(), "4242-7"));
    assert!(!in_use(Some(dir.path()), &theirs));
    assert!(!in_use(None, &theirs), "settings nobody shares");
    // A record from before owners were written: its process is long gone.
    assert!(!in_use(Some(dir.path()), &record(0x82, "")));
    // This process knows its own windows.
    let mine = record(0x83, owner::me());
    assert!(!in_use(Some(dir.path()), &mine));
}

#[test]
fn a_second_app_leaves_the_first_apps_terminal_ui_alone_until_it_is_gone() {
    let dir = scratch();
    let (client, mut desk) = fixture();
    desk.prefs = rune::prefs::Prefs::at(dir.path().join("prefs.json")).into();
    if let Some(topology) = &mut desk.connection.topology {
        topology.authority = Some(authority(1));
        topology.sessions[1] = ephemeral(2, "tui", 0x84);
    }
    // Another process of the app is in its terminal UI on this server.
    let theirs = vec![record(0x84, "4242-9")];
    assert!(desk.prefs.set("bare_sessions", &theirs).is_ok());
    let running = owner::hold(dir.path(), "4242-9");

    desk.settle_bare(&client);
    assert!(killed(&client).is_empty(), "in use, in a window of theirs");
    let kept: Vec<Made> = crate::prefs_value::get(&desk.prefs, "bare_sessions").unwrap_or_default();
    assert_eq!(kept, theirs);

    // It quit without ending it: the next connection does.
    drop(running);
    assert!(gone(dir.path(), "4242-9"));
    desk.connection.view_epoch += 1;
    desk.settle_bare(&client);
    assert_eq!(killed(&client), [key(0x84)]);
}

#[test]
fn a_record_names_the_process_that_made_it() {
    let dir = scratch();
    let (_client, mut desk) = fixture();
    desk.prefs = rune::prefs::Prefs::at(dir.path().join("prefs.json")).into();
    desk.claim_bare(key(0x85));
    let kept: Vec<Made> = crate::prefs_value::get(&desk.prefs, "bare_sessions").unwrap_or_default();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].owner, owner::me());
    assert!(owner::alive(dir.path(), owner::me()), "its mark is held");
    release(key(0x85));
}

#[test]
fn each_connection_is_swept_once_and_a_replaced_one_is_another() {
    use crate::desk::link::Replacement;

    let (client, mut desk) = fixture();
    let leftover = |desk: &mut Desk, made: u8| {
        if let Some(topology) = &mut desk.connection.topology {
            topology.authority = Some(authority(1));
            topology.sessions[2] = ephemeral(3, "tui-2", made);
        }
        desk.claim_bare(key(made));
        release(key(made));
    };
    leftover(&mut desk, 0x86);
    desk.settle_bare(&client);
    assert_eq!(killed(&client), [key(0x86)]);
    let (topology, epoch) = (desk.connection.topology.clone(), desk.connection.view_epoch);

    // The client is replaced. Its successor counts its transports from one
    // again, so its first connection has the number the old one had.
    desk.replace_connection(Replacement::Retry);
    desk.connection.client = Some(client.clone());
    desk.connection.status = Status::Attached;
    desk.connection.topology = topology;
    desk.connection.seed_view_sources(&[1; 16], &[]);
    assert_eq!(desk.connection.view_epoch, epoch, "the same number");
    leftover(&mut desk, 0x87);
    let _ = sent(&client);
    desk.settle_bare(&client);
    assert_eq!(killed(&client), [key(0x87)], "a new connection: swept");
    desk.forget_bare_made(key(0x86));
    desk.forget_bare_made(key(0x87));
}
