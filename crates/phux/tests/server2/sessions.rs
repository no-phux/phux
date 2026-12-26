//! Going from one session to another in `phux2-attach`, and making one.

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::activation::SessionLifetime;
use phux_core::block::CloseTarget;
use phux_core::resource::{LaunchSpec, TerminalLaunch};
use phux_core::{OperationId, SessionKey};
use phux_server::server2::SHELL;

use crate::client::{Client, rand_bytes, same};
use crate::desk::{Desk, with_sh};
use crate::life::{flavor, options, session, sh};
use crate::open::{has, server};
use crate::server::{Server, until};

/// The first session is the server's to choose, by the person's config.
#[test]
fn a_session_without_a_name_is_what_the_config_says() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/phux");
    std::fs::create_dir_all(&config).unwrap();
    let text = "[defaults]\nsession-name-template = '${cwd-basename} ${random-name}'\n\
        spawn-on-attach = 'pwd > ran; exec cat'\n";
    std::fs::write(config.join("config.toml"), text).unwrap();
    let place = home.path().join("place");
    std::fs::create_dir(&place).unwrap();
    let server = Server::at(home);
    let mut client = Client::new(&server.socket());
    let ensure = |name: &str| {
        let launch = LaunchSpec::Terminal(TerminalLaunch {
            cwd: Some(place.clone()),
            ..TerminalLaunch::default()
        });
        let shell = Opening::new(flavor(SHELL), options(serde_json::to_vec(&launch).unwrap()));
        let none = same(&serde_json::json!({}));
        let tabs = [OpenTab::of(shell)];
        Request::ensure_session(name.to_owned(), SessionLifetime::Persistent, none, &tabs)
    };
    let operation = OperationId::from_bytes(rand_bytes());
    let made = client.apply(operation, &ensure("")).unwrap();
    let ran = until("it ran there", || {
        std::fs::read_to_string(place.join("ran"))
            .ok()
            .filter(|ran| !ran.is_empty())
    });
    assert!(ran.trim_end().ends_with("/place"), "{ran}");
    // The answer was lost, and it is asked again.
    let again = client.apply(operation, &ensure("")).unwrap();
    assert_eq!(made.session, again.session);
    let all = names(&mut client);
    assert!(all.len() == 1 && all[0].starts_with("place "), "{all:?}");

    // One with a name is only that.
    std::fs::remove_file(place.join("ran")).unwrap();
    client.done(&ensure("mine"));
    assert_eq!(names(&mut client)[0], "mine");
    assert!(!place.join("ran").exists());
}

/// "work", and "play" beside it, each with a shell.
fn two(server: &Server) -> (Client, SessionKey) {
    with_sh(server);
    let mut client = Client::new(&server.socket());
    let play = session(&mut client, "play");
    client.done(&Request::open_tab(play, None, &OpenTab::of(sh())));
    (client, play)
}

/// What was typed for a session that did not come ran nowhere.
fn runs_only_this(desk: &mut Desk, line: &str, output: &str) {
    desk.shows("What was typed for it is left out.");
    desk.runs(line, output);
    assert_eq!(desk.times_written("wrong"), 0);
}

fn names(client: &mut Client) -> Vec<String> {
    let view = client.host_view();
    let lines = view.sessions.iter().filter(|line| line.blocks > 0);
    let mut names: Vec<_> = lines.map(|line| line.session.name.clone()).collect();
    names.sort();
    names
}

/// What is typed after the keys is for the other session, and each one is
/// left as it was.
#[test]
fn a_person_goes_from_session_to_session() {
    let server = server();
    two(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))work", "2work");
    desk.types(b"\x01%clear; echo $((2+1))right\r");
    desk.until("a split", |screen| has(screen, true, "3right"));
    desk.types(b"\x01Nclear; echo $((3+1))play\r");
    desk.until("the other one", |screen| {
        has(screen, false, "4play") && screen.iter().all(|line| !line.contains('│'))
    });
    desk.types(b"\x01)");
    desk.until("back in the first", |screen| {
        has(screen, false, "2work") && has(screen, true, "3right")
    });
    desk.types(b"\x01P");
    desk.until("the other one again", |screen| has(screen, false, "4play"));
    desk.types(b"\x01s");
    desk.shows("Sessions");
    desk.types(b"work\r");
    desk.until("the one that was chosen", |screen| {
        has(screen, true, "3right")
    });
    desk.detaches();
}

#[test]
fn a_person_makes_a_session_and_ends_one() {
    let server = server();
    let mut client = with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))work", "2work");
    desk.types(b"\x01C");
    desk.shows("New session");
    desk.types(b"quince\rclear; echo $((2+1))quince\r");
    desk.until("the new one", |screen| has(screen, false, "3quince"));
    assert_eq!(names(&mut client), ["quince", "work"]);
    // A name that is taken: the person stays, and is told.
    desk.types(b"\x01Cwork\r");
    desk.shows("That did not work");
    desk.until("still here", |screen| has(screen, false, "3quince"));
    desk.types(b"\x01)");
    desk.until("the first", |screen| has(screen, false, "2work"));
    desk.types(b"\x01:kill session\r");
    desk.shows("End session work");
    desk.types(b"y");
    until("it ends", || {
        (names(&mut client) == ["quince"]).then_some(())
    });
}

/// A command for a session that has ended does not run in the one on screen.
#[test]
fn what_is_typed_for_a_session_that_ended_runs_nowhere() {
    let server = server();
    let (mut client, play) = two(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))work", "2work");
    desk.types(b"\x01)echo wrong\r");
    desk.shows("There is no session before this one.");
    runs_only_this(&mut desk, "echo $((2+1))work", "3work");
    desk.types(b"\x01Nclear; echo $((1+1))play\r");
    desk.until("the other one", |screen| has(screen, false, "2play"));
    desk.types(b"\x01)");
    desk.until("the first", |screen| has(screen, false, "3work"));

    // It ends while it is in the list.
    desk.types(b"\x01s");
    desk.shows("Sessions");
    desk.shows("play");
    client.done(&Request::close(CloseTarget::Session(play), 0));
    desk.types(b"play\recho wrong\r");
    desk.shows("There is no session play.");
    runs_only_this(&mut desk, "echo $((3+1))work", "4work");
    desk.types(b"\x01)");
    desk.types(b"echo wrong\r");
    desk.shows("Can't go there");
    runs_only_this(&mut desk, "echo $((4+1))work", "5work");
    // It would have been seen.
    desk.runs("echo wrong", "wrong");
    assert!(desk.was_written("wrong"));
    desk.detaches();
}

/// Nor when the server does not answer.
#[test]
fn what_is_typed_while_nobody_answers_runs_nowhere() {
    let server = server();
    two(&server);
    let mut desk = Desk::new(&server, "work");
    desk.types(b"\x01Nclear; echo $((1+1))play\r");
    desk.until("the other one", |screen| has(screen, false, "2play"));
    desk.types(b"\x01)clear; echo $((1+1))work\r");
    desk.until("the first", |screen| has(screen, false, "2work"));
    for (keys, n) in [(b"\x01)", 2), (b"\x01N", 3)] {
        server.freeze(true);
        desk.types(keys);
        desk.types(b"echo wrong\r");
        desk.shows("takes too long");
        server.freeze(false);
        let line = format!("echo $(({n}+1))work");
        runs_only_this(&mut desk, &line, &format!("{}work", n + 1));
    }
    desk.detaches();
}
