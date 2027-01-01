//! How a server is started for whoever needs one, how that fails, and which
//! signals end it.

use std::collections::BTreeSet;
use std::error::Error;
use std::fs::{self, Permissions};
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process};
use serde_json::Value;

use crate::line::Computer;
use crate::person::configure;
use crate::server::{built, runs, until};

type Tested<T = ()> = Result<T, Box<dyn Error>>;

const ENSURE: [&str; 3] = ["server", "--ensure", "--json"];

fn status(here: &Computer) -> Tested<Value> {
    Ok(here.phux(&["status", "--json"])?.json())
}

fn pid(here: &Computer) -> Tested<Pid> {
    let pid = status(here)?["pid"].as_i64().ok_or("no process")?;
    Ok(Pid::from_raw(pid.try_into()?).ok_or("no process")?)
}

/// Its log is for a file, and its folder for its owner.
#[test]
fn it_is_started_once_and_said_so() -> Tested {
    let here = Computer::new()?;
    let state = here.home.path().join("state/phux-dev");
    fs::create_dir_all(&state)?;
    fs::set_permissions(&state, Permissions::from_mode(0o755))?;
    // One that fell left its socket.
    fs::create_dir_all(here.socket().parent().ok_or("no folder")?)?;
    drop(UnixListener::bind(here.socket())?);
    let first = here.phux(&ENSURE)?.json();
    assert_eq!(first["running"], true, "{first}");
    assert_eq!(first["disposition"], "daemon_started", "{first}");
    assert_eq!(first["socket"], here.socket().display().to_string());
    let by = pid(&here)?;
    let second = here.phux(&ENSURE)?.json();
    assert_eq!(second["disposition"], "reused", "{second}");
    assert_eq!(second["socket"], first["socket"]);
    assert_eq!(pid(&here)?, by);

    let log = fs::read_to_string(first["server_log"].as_str().ok_or("no log")?)?;
    assert!(!log.is_empty() && !log.contains('\u{1b}'), "{log}");
    let mode = fs::metadata(&state)?.permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "{mode:o}");
    here.stops()
}

/// Its edge may be a development build where phux is none. They would look for
/// each other's files in two places.
#[test]
fn one_home_has_one_state_folder() -> Tested {
    let mut here = Computer::new()?;
    let program = here.home.path().join("own/phux");
    fs::copy(built("phux"), &program)?;
    let edge = Path::new(&built("phux")).with_file_name("phux-edge");
    if edge.exists() {
        fs::copy(edge, program.with_file_name("phux-edge"))?;
    }
    here.program = program;
    here.does(&["server", "--ensure"])?;
    here.does(&["new", "--json", "-s", "work"])?;
    here.does(&[
        "mail", "send", "bob", "-m", "hello", "--as", "ann", "-t", "work",
    ])?;
    here.phux(&["pair", "--json"])?;
    here.does(&["server", "restart"])?;
    here.stops()?;
    let mut profiles = BTreeSet::new();
    for one in fs::read_dir(here.home.path().join("state"))? {
        let name = one?.file_name().into_string().map_err(|_| "no text")?;
        profiles.insert(name.trim_end_matches(".two").to_owned());
    }
    assert_eq!(profiles.len(), 1, "{profiles:?}");
    Ok(())
}

/// A path that somebody got wrong names something of theirs.
#[test]
fn what_is_no_socket_stays_and_no_server_starts() -> Tested {
    let here = Computer::new()?;
    let notes = here.own();
    fs::write(&notes, "mine")?;
    let link = here.home.path().join("own/link");
    std::os::unix::fs::symlink(&notes, &link)?;
    for path in [&notes, &link] {
        let path = path.to_str().ok_or("no text")?;
        for args in [
            &["server", "--ensure"][..],
            &["server"],
            &["ls"],
            &["ls", "--json"],
            &["new", "--json", "-s", "work"],
            &["status"],
            &["server", "stop", "--yes"],
        ] {
            let said = here.phux(&[&["--socket", path], args].concat())?;
            assert_eq!(said.code, Some(1), "{args:?}: {said:?}");
            assert!(said.err.contains("not a socket"), "{args:?}: {said:?}");
            assert!(said.err.contains("PHUX_SOCKET"), "{args:?}: {said:?}");
            assert!(!said.err.contains("--ensure`"), "{args:?}: {said:?}");
        }
    }
    assert_eq!(fs::read(&notes)?, b"mine");
    assert_eq!(fs::read_link(&link)?, notes);
    // Nor is anything put beside it.
    assert_eq!(fs::read_dir(here.home.path().join("own"))?.count(), 2);
    Ok(())
}

/// It has its address before it starts anything: a program that it starts may
/// call it at once. So one that can't have it has started nothing.
#[test]
fn it_starts_nothing_before_it_can_be_reached() -> Tested {
    let here = Computer::new()?;
    let folder = here.socket();
    let folder = folder.parent().ok_or("no folder")?;
    fs::create_dir_all(folder)?;
    fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    let other = UnixListener::bind(here.socket())?;
    let said = here.phux(&["server", "--session", "early"])?;
    assert_ne!(said.code, Some(0), "{said:?}");
    assert!(said.err.contains("already"), "{said:?}");
    drop(other);

    here.phux(&ENSURE)?.json();
    let sessions = here.phux(&["ls"])?;
    assert_eq!(sessions.code, Some(0), "{sessions:?}");
    assert!(!sessions.out.contains("early"), "{sessions:?}");
    here.stops()
}

/// Whoever reads the output of the command to its end would wait for the
/// server.
#[test]
fn it_holds_nothing_of_who_started_it() -> Tested {
    let here = Computer::new()?;
    let (mut reads, writes) = std::io::pipe()?;
    let mut command = here.command(&["server", "--ensure"]);
    let ended = command
        .stdout(writes.try_clone()?)
        .stderr(writes)
        .status()?;
    drop(command);
    assert!(ended.success());
    // This ends only when nobody can write any more.
    reads.read_to_string(&mut String::new())?;
    UnixStream::connect(here.socket())?;
    here.stops()
}

#[test]
fn why_it_did_not_start_is_said() -> Tested {
    let here = Computer::new()?;
    let locked = here.home.path().join("locked");
    fs::create_dir(&locked)?;
    fs::set_permissions(&locked, Permissions::from_mode(0o500))?;
    let locked = locked.join("phux2.sock");
    let locked = locked.to_str().ok_or("no text")?;
    let said = here.phux(&["--socket", locked, "server", "--ensure"])?;
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("the server didn't start: "), "{said:?}");
    assert!(said.err.contains("server.log"), "{said:?}");
    let new = ["--socket", locked, "new", "--json", "-s", "work"];
    let said = here.phux(&new)?;
    assert_eq!((said.code, said.out.as_str()), (Some(1), ""), "{said:?}");
    let refused: Value = serde_json::from_str(&said.err)?;
    assert_eq!(refused["error"]["code"], "no_server", "{refused}");
    let why = refused["error"]["auto_start_error"].as_str();
    assert!(why.is_some_and(|why| why.contains("the server didn't start: ")));

    let long = here.home.path().join("x".repeat(200));
    let long = long.to_str().ok_or("no text")?;
    let said = here.phux(&["--socket", long, "server", "--ensure"])?;
    assert_ne!(said.code, Some(0), "{said:?}");

    configure(here.home.path(), "[chrome]\ndim-unfocused = \"yes\"\n")?;
    let said = here.phux(&["server", "--ensure"])?;
    assert_eq!(said.code, Some(1), "{said:?}");
    let why = "chrome.dim-unfocused: must be true or false, not \"yes\"";
    assert!(said.err.contains(why), "{said:?}");
    assert!(said.err.contains("phux config check"), "{said:?}");
    assert!(!here.socket().exists());
    Ok(())
}

/// A config that nobody ever writes to the end.
#[test]
fn a_start_that_hangs_is_given_up() -> Tested {
    let here = Computer::new()?;
    let config = here.home.path().join(".config/phux/config.toml");
    fs::remove_file(&config)?;
    let made = std::process::Command::new("mkfifo").arg(config).status()?;
    assert!(made.success());
    let mut command = here.command(&["server", "--ensure"]);
    let started = Instant::now();
    let output = command.env(phux::ENSURE_TIMEOUT_ENV, "1").output()?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(!here.socket().exists());
    Ok(())
}

/// One is what `systemctl reload` sends, the other what ends a service.
#[test]
fn one_signal_reads_the_config_again_and_another_ends_it() -> Tested {
    let here = Computer::new()?;
    let new = ["new", "--json", "-s", "first", "--", "sleep", "60"];
    here.does(&new)?;
    let server = pid(&here)?;
    let blocks = here.blocks()?;
    configure(here.home.path(), "[defaults]\nshell = \"/bin/cat\"\n")?;
    kill_process(server, Signal::HUP)?;
    // What it reads then is for what comes next.
    until("it was read", || {
        here.does(&["spawn", "--session", "first"]).ok()?;
        let listed = here.phux(&["ls", "--json"]).ok()?.json();
        let mut blocks = listed["blocks"].as_array()?.iter();
        blocks.find(|block| block["program"] == "cat").map(drop)
    });
    assert_eq!(pid(&here)?, server);
    assert!(here.blocks()?.contains(&blocks[0]));

    kill_process(server, Signal::TERM)?;
    until("it ended", || {
        (!runs(server.as_raw_nonzero().get().unsigned_abs())).then_some(())
    });
    assert!(!here.socket().exists());
    Ok(())
}

/// What the person's profile adds is found in a shell that a service started,
/// since nobody signed in before.
#[test]
fn a_service_starts_login_shells() -> Tested {
    for is_service in [true, false] {
        let here = Computer::new()?;
        fs::write(here.home.path().join(".profile"), "FROM_PROFILE=yes\n")?;
        let mut server = here.command(&["server", "--session", "work"]);
        if is_service {
            server.env("PHUX_SERVICE_MANAGED", "1");
        }
        let mut server = server.stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        until("a server", || UnixStream::connect(here.socket()).ok());
        let line = "echo \"it is $FROM_PROFILE.\"";
        here.does(&["send-keys", "work", line, "Enter"])?;
        let says = if is_service { "it is yes." } else { "it is ." };
        here.does(&["wait", "work", "--until", says])?;
        here.stops()?;
        server.wait()?;
    }
    Ok(())
}
