//! A terminal from its opening to after a restart.

use std::path::Path;
use std::time::Duration;

use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{
    BlockKey, CloseTarget, FlavorRef, OnEnd, Opaque, Outcome, PlaceAt, RunState, Side,
};
use phux_core::{LaunchSpec, OperationId, SessionKey, SessionLifetime, TerminalLaunch};
use phux_protocol::v2 as wire;
use phux_server::server::{COMMAND, CREATOR, OPTIONS, SHELL, SOCKET};

use crate::client::{Client, rand_bytes, same};
use crate::server::{Server, program, runs, until};

pub fn flavor(name: &str) -> FlavorRef {
    FlavorRef {
        creator: CREATOR.parse().unwrap(),
        flavor: name.parse().unwrap(),
        from: None,
        base: None,
    }
}

pub fn options(bytes: Vec<u8>) -> Opaque {
    Opaque {
        format: OPTIONS.into(),
        bytes: bytes.into(),
    }
}

/// The person's shell.
pub fn shell() -> Opening {
    Opening::new(flavor(SHELL), options(Vec::new()))
}

/// A shell that is the same for everyone who runs this.
pub fn sh() -> Opening {
    command(&["/bin/sh"])
}

/// One command.
pub fn command(argv: &[&str]) -> Opening {
    let launch = LaunchSpec::Terminal(TerminalLaunch {
        argv: argv.iter().map(ToString::to_string).collect(),
        ..TerminalLaunch::default()
    });
    let options = options(serde_json::to_vec(&launch).unwrap());
    Opening::new(flavor(COMMAND), options)
}

pub fn made(applied: &wire::Applied) -> BlockKey {
    same(&applied.blocks[0].block.block)
}

/// A session of the client's own, which it watches.
pub fn session(client: &mut Client, name: &str) -> SessionKey {
    let create = Request::create_session(
        name.to_owned(),
        SessionLifetime::Persistent,
        same(&serde_json::json!({})),
        &[],
    );
    let session = same(&client.done(&create).session.unwrap());
    client.watch(session);
    session
}

/// "work" with one tab, whose shell is the same for everyone who runs this.
pub fn with_sh(server: &Server) -> Client {
    with_sh_at(&server.socket())
}

/// The same on whatever serves there.
pub fn with_sh_at(socket: &Path) -> Client {
    let mut client = Client::new(socket);
    let key = session(&mut client, "work");
    client.done(&Request::open_tab(key, None, &OpenTab::of(sh())));
    client
}

pub fn state(client: &Client, block: BlockKey) -> Option<RunState> {
    let block = client.mirror.view()?.block(block)?;
    Some(block.run.as_ref()?.state)
}

/// The number after `mark` in a view, which only the program can have
/// written: it was typed another way.
pub fn number(client: &mut Client, stream: phux_protocol::ids::StreamId, mark: &str) -> u32 {
    let find = |text: &str| -> Option<u32> {
        let after = &text[text.rfind(mark)? + mark.len()..];
        let end = after.find(|c: char| !c.is_ascii_digit())?;
        after[..end].parse().ok()
    };
    client.until(mark, |client| find(&client.views[&stream].text()).is_some());
    find(&client.views[&stream].text()).unwrap()
}

#[test]
fn a_terminal_from_hello_to_after_a_restart() {
    let mut server = Server::that_waits();
    let mut client = Client::new(&server.socket());
    let intake = client.host_view().intake;
    assert!(
        client
            .host_view()
            .sessions
            .iter()
            .any(|line| { line.session.key == intake })
    );
    let session = session(&mut client, "work");

    // Open one, and see what it writes.
    let opened = client.done(&Request::open_tab(session, None, &OpenTab::of(sh())));
    let one = made(&opened);
    client.until("it runs", |client| {
        state(client, one) == Some(RunState::Running)
    });
    let view = client.open_view(one, Some((90, 25)));
    client.type_in(view, "echo pid''-$$ phux-[$PHUX_SOCKET]\n");
    let pid = number(&mut client, view, "pid-");
    client.shows(view, "phux2.sock]");
    assert!(runs(pid));

    // Resize it.
    client.type_in(view, "stty size\n");
    client.shows(view, "25 90");
    client.resize(view, 100, 30);
    client.until("a new size", |client| {
        let size = client.views[&view].size.as_ref();
        size.is_some_and(|size| (size.width, size.height) == (100, 30))
    });
    client.type_in(view, "stty size\n");
    client.shows(view, "30 100");
    let live = client.mirror.view().unwrap().live_of(one).unwrap().clone();
    let size = live.size.unwrap();
    assert_eq!(size.owner.unwrap().id, client.id);

    // Open another beside it, move that to a tab of its own, and close it.
    let cat = command(&["/bin/cat"]);
    let beside = PlaceAt::Beside {
        block: one,
        side: Side::Right,
        share: None,
    };
    let two = made(&client.done(&Request::open(&cat, beside, None)));
    client.until("both", |client| {
        state(client, two) == Some(RunState::Running)
    });
    let tabs = |client: &Client| {
        let view = client.mirror.view().unwrap();
        (view.tab_of(one).unwrap(), view.tab_of(two).unwrap())
    };
    assert_eq!(tabs(&client).0, tabs(&client).1);
    let alone = PlaceAt::NewTab {
        session,
        index: Some(0),
        name: Some("cat".to_owned()),
    };
    client.done(&Request::place(two, alone));
    client.until("two tabs", |client| tabs(client).0 != tabs(client).1);
    let view = client.open_view(two, Some((80, 24)));
    client.type_in(view, "moo\n");
    // What was typed and what cat says. Either may come in a picture, which
    // has no line ends.
    client.until("moo twice", |client| {
        let shown = &client.views[&view].bytes;
        shown.windows(3).filter(|part| part == b"moo").count() == 2
    });
    client.done(&Request::close(CloseTarget::Block(two), 0));
    client.until("one is left", |client| {
        client.mirror.view().unwrap().block(two).is_none() && client.views[&view].end.is_some()
    });

    // What it was told is what a new read gives, once no more is to come.
    client.until("the shell's folder", |client| {
        let live = client.mirror.view().unwrap().live_of(one);
        let status = live.and_then(|live| live.status.as_ref());
        status.is_some_and(|status| status.directory.is_some())
    });
    let told = client.mirror.view().unwrap().clone();
    let read = client.read();
    _ = client.mirror.read(read);
    assert_eq!(client.mirror.view(), Some(&told));

    // Find it again.
    server.restart();
    assert!(!runs(pid), "a program outlived its server");
    let mut client = Client::new(&server.socket());
    client.watch(session);
    let found = client.mirror.view().unwrap();
    assert_eq!(found.session().name, "work");
    assert_eq!(found.blocks().count(), 1);
    let block = found.block(one).unwrap();
    let run = block.run.as_ref().unwrap();
    assert_eq!(run.state, RunState::Ended);
    assert_eq!(
        run.outcome.as_ref().unwrap().known(),
        Some(&Outcome::Unobserved)
    );
    client.done(&Request::run_again(one, block.revision, None));
    client.until("again", |client| {
        state(client, one) == Some(RunState::Running)
    });
    let view = client.open_view(one, Some((80, 24)));
    client.type_in(view, "echo pid''-$$\n");
    assert_ne!(number(&mut client, view, "pid-"), pid);
}

#[test]
fn a_crash_loses_programs_and_no_records() {
    let mut server = Server::that_waits();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    // One goes with its terminal. The other does not care.
    let one = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(sh()))));
    let deaf = command(&[
        "/bin/sh",
        "-c",
        "trap '' HUP; echo pid-$$.; while :; do sleep 1; done",
    ]);
    let two = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(deaf))));
    client.until("both run", |client| {
        [one, two].map(|block| state(client, block)) == [Some(RunState::Running); 2]
    });
    let view = client.open_view(two, None);
    let pid = number(&mut client, view, "pid-");

    server.crash();
    let mut client = Client::new(&server.socket());
    client.watch(session);
    assert_eq!(state(&client, one), Some(RunState::Ended));
    // Nobody knows more of it than that it was there.
    assert!(runs(pid));
    assert_eq!(state(&client, two), Some(RunState::Lost));
    client.done(&Request::close(CloseTarget::Block(two), 0));
    until("a lost program is ended", || (!runs(pid)).then_some(()));
}

/// As in a container whose first program does not know that it is one: the
/// programs of the killed server come to it, and it collects none.
#[cfg(target_os = "linux")]
#[test]
fn a_program_that_nobody_collects_has_ended() {
    nix::sys::prctl::set_child_subreaper(true).unwrap();
    let mut server = Server::that_waits();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(sh()))));
    client.until("it runs", |client| {
        state(client, block) == Some(RunState::Running)
    });
    let view = client.open_view(block, Some((80, 24)));
    client.type_in(view, "echo pid''-$$.\n");
    let pid = number(&mut client, view, "pid-");

    server.crash();
    let mut client = Client::new(&server.socket());
    client.watch(session);
    assert_eq!(state(&client, block), Some(RunState::Ended));
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    assert!(stat.contains(") Z "), "it was collected: {stat}");
}

#[test]
fn a_server_that_is_ended_tells_its_clients() {
    let mut server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let one = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(sh()))));
    let mut other = Client::new(&server.socket());
    client.until("it runs", |client| {
        state(client, one) == Some(RunState::Running)
    });
    assert!(server.end().success());
    for client in [&mut client, &mut other] {
        assert_eq!(client.last_words(), "the server is shutting down");
        assert!(client.is_over());
    }
}

#[test]
fn a_block_that_ends_says_how_and_keeps_its_last_picture() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let mut opening = command(&["/bin/sh", "-c", "echo by''e; exit 3"]);
    opening.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    client.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    let run = client
        .mirror
        .view()
        .unwrap()
        .block(block)
        .unwrap()
        .run
        .clone();
    let outcome = run.unwrap().outcome.clone().unwrap();
    assert_eq!(outcome.known(), Some(&Outcome::Exited { code: 3 }));
    let view = client.open_view(block, None);
    client.until("its end", |client| client.views[&view].end.is_some());
    assert!(client.views[&view].text().contains("bye"));
}

#[test]
fn asking_twice_does_it_once() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let request = Request::open_tab(session, None, &OpenTab::of(sh()));
    let operation = OperationId::from_bytes(rand_bytes());
    let first = client.apply(operation, &request).unwrap();
    let second = client.apply(operation, &request).unwrap();
    assert!(!first.again && second.again);
    assert_eq!(made(&first), made(&second));
    assert_eq!(client.read().blocks.len(), 1);

    let missing = Request::rename_block(BlockKey::from_bytes([9; 16]), None);
    let no = client.apply(OperationId::from_bytes(rand_bytes()), &missing);
    assert_eq!(
        no.unwrap_err().outcome,
        Some(wire::server::Failure::Refused)
    );
}

/// Whichever that is, so nothing is typed into it.
#[test]
fn the_persons_shell_needs_no_options() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(shell()))));
    client.until("it runs", |client| {
        state(client, block) == Some(RunState::Running)
    });
    client.done(&Request::close(CloseTarget::Block(block), 0));
    client.until("it is gone", |client| {
        client.mirror.view().unwrap().block(block).is_none()
    });
}

/// Closing what runs is nothing to warn of.
#[test]
fn a_block_closed_while_it_runs_ends_quietly() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("two");
    let mut server = program(home.path()).spawn().unwrap();
    let socket = dir.join(SOCKET);
    let mut client = Client::new(&socket);
    let key = session(&mut client, "work");
    let block = made(&client.done(&Request::open_tab(key, None, &OpenTab::of(sh()))));
    let view = client.open_view(block, Some((80, 24)));
    client.type_in(view, "echo $((6*7))now\n");
    client.shows(view, "42now");
    client.done(&Request::close(CloseTarget::Block(block), 0));
    // It looks every 20 ms whether the program is gone.
    std::thread::sleep(Duration::from_millis(500));
    let pid = rustix::process::Pid::from_child(&server);
    rustix::process::kill_process(pid, rustix::process::Signal::TERM).unwrap();
    assert!(server.wait().unwrap().success());
    let mut said = String::new();
    let mut log = server.stderr.take().unwrap();
    std::io::Read::read_to_string(&mut log, &mut said).unwrap();
    assert!(!said.contains("WARN"), "{said}");
}

/// For as long as a close can be undone its program runs on, and no longer:
/// also when whoever asked is gone, or the server that was asked.
#[test]
fn a_close_ends_when_it_can_not_be_undone_any_more() {
    let mut server = Server::new();
    let mut client = Client::new(&server.socket());
    let key = session(&mut client, "work");
    let mut open = || made(&client.done(&Request::open_tab(key, None, &OpenTab::of(sh()))));
    let (soon, later) = (open(), open());
    let view = client.open_view(soon, Some((80, 24)));
    client.type_in(view, "echo pid''-$$.\n");
    let pid = number(&mut client, view, "pid-");
    client.done(&Request::close(CloseTarget::Block(later), 4_000));
    client.done(&Request::close(CloseTarget::Block(soon), 700));
    drop(client);
    assert!(runs(pid), "it can be undone yet");
    until("its program ends", || (!runs(pid)).then_some(()));
    let blocks = |server: &Server| {
        let mut client = Client::new(&server.socket());
        client.watch(key);
        let view = client.mirror.view().unwrap();
        (view.block(soon).is_some(), view.block(later).is_some())
    };
    assert_eq!(blocks(&server), (false, true), "the other has time yet");
    server.restart();
    until("the other ends too", || (!blocks(&server).1).then_some(()));
}

/// What ended with a server begins again with the next one. What somebody had
/// asked to stop ends, however long that takes, and does not.
#[test]
fn what_was_asked_to_stop_does_not_begin_again_after_a_crash() {
    let mut server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let slow = "trap '' HUP TERM; echo pid-$$.; n=0; \
        while [ $n -lt 30 ]; do sleep 0.1; n=$((n+1)); done";
    let mut open = || {
        let mut opening = command(&["/bin/sh", "-c", slow]);
        opening.block.on_end = OnEnd::Keep;
        opening.block.facts.can_run_again = true;
        let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
        let view = client.open_view(block, Some((80, 24)));
        (block, number(&mut client, view, "pid-"))
    };
    let (stopped, goes_on) = (open(), open());
    let run = |client: &Client, block| {
        let view = client.mirror.view().unwrap();
        view.block(block).unwrap().run.clone().unwrap()
    };
    let first = run(&client, stopped.0).id;
    client.done(&Request::stop(stopped.0, first, false));
    server.crash();
    let mut client = Client::new(&server.socket());
    client.watch(session);
    client.until("the other runs again", |client| {
        run(client, goes_on.0).id != first && state(client, goes_on.0) == Some(RunState::Running)
    });
    client.until("it ended", |client| {
        state(client, stopped.0) == Some(RunState::Ended)
    });
    assert_eq!(run(&client, stopped.0).id, first);
    assert!(!runs(stopped.1));
}

/// A system that is going down asks everything to end at once, and a program
/// may be gone before the server hears of it.
#[test]
fn a_program_that_the_system_ends_with_the_server_is_not_closed() {
    use rustix::process::{Pid, Signal, kill_process};

    let mut server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let mut open = |ends: &str| {
        let says = format!("{ends} echo pid-$$.; while :; do sleep 0.1; done");
        let program = command(&["/bin/sh", "-c", &says]);
        let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(program))));
        let view = client.open_view(block, Some((80, 24)));
        (block, number(&mut client, view, "pid-"))
    };
    let (dies, says_so) = (open(""), open("trap 'exit 143' TERM;"));
    let alone = open("");
    let end = |pid: u32| {
        let pid = Pid::from_raw(pid.try_into().unwrap()).unwrap();
        kill_process(pid, Signal::TERM).unwrap();
    };
    // By itself such an end is one like any other.
    end(alone.1);
    client.until("its block goes", |client| state(client, alone.0).is_none());

    server.freeze(true);
    for (_, pid) in [dies, says_so] {
        end(pid);
        until("it is gone", || (!runs(pid)).then_some(()));
    }
    server.restart_frozen();
    let mut client = Client::new(&server.socket());
    client.watch(session);
    for (block, _) in [dies, says_so] {
        assert!(state(&client, block).is_some(), "its block is closed");
    }
}
