//! `phux server` on a 2.0 server's socket, and a 1.x one beside it.

use std::error::Error;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{OnEnd, RunState};
use phux_server::server2::serve;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::cli::Said;
use crate::client::Client;
use crate::common::PtyAttach;
use crate::life::{made, session, shell, state};
use crate::server::{SOON, built, in_this_thread, plain, until};

type Tested = Result<(), Box<dyn Error>>;

/// A computer on which nothing of phux was there yet.
pub struct Computer {
    pub home: tempfile::TempDir,
}

impl Computer {
    pub fn new() -> Result<Self, Box<dyn Error>> {
        let home = tempfile::tempdir()?;
        std::fs::create_dir(home.path().join("run"))?;
        // Not the shell of whoever runs this, which may ask something first.
        crate::person::configure(home.path(), "[defaults]\nshell = \"/bin/sh\"\n")?;
        Ok(Self { home })
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let home = self.home.path();
        let mut command = Command::new(built("phux"));
        command
            .env_clear()
            .env("HOME", home)
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_RUNTIME_DIR", home.join("run"))
            .env("PHUX_SOCKET", self.socket())
            .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
            .env("SHELL", "/bin/sh")
            .current_dir(home)
            .stdin(Stdio::null())
            .args(args);
        command
    }

    /// The phux of a person who has not updated: a released 1.x, on the socket
    /// that it has here.
    pub fn in_1x(&self, args: &[&str]) -> Command {
        self.runs_1x(&self.program_1x().unwrap(), args)
    }

    /// On a Mac it is where phux keeps its versions, or this one would not
    /// start it.
    fn program_1x(&self) -> Result<PathBuf, Box<dyn Error + Send + Sync>> {
        let program = phux_old_server::program()?;
        if !cfg!(target_os = "macos") {
            return Ok(program);
        }
        let version = "Library/Application Support/sh.phux/Server/Versions/v0";
        let folder = self
            .home
            .path()
            .join(version)
            .join("phux Server.app/Contents/MacOS");
        let kept = folder.join("phux");
        if !kept.exists() {
            std::fs::create_dir_all(folder)?;
            std::fs::copy(program, &kept)?;
        }
        Ok(kept)
    }

    fn runs_1x(&self, program: &Path, args: &[&str]) -> Command {
        let mut old = Command::new(program);
        let environment = self.command(&[]);
        let set = environment
            .get_envs()
            .filter_map(|(name, value)| Some((name, value?)));
        old.env_clear()
            .envs(set)
            .env("PHUX_SOCKET", self.old())
            // Where this phux, a dev build, looks for what it left.
            .env("PHUX_PROFILE", "dev")
            // Else it takes fixed ports, which are others'.
            .env("PHUX_NO_AUTO_LISTEN", "1")
            .env("PHUX_NO_UPDATE_CHECK", "1")
            .current_dir(self.home.path())
            .stdin(Stdio::null())
            .args(args);
        old
    }

    /// `phux ARGS` of whoever has the server on `socket`.
    pub fn command_at(&self, socket: &Path, args: &[&str]) -> Command {
        if socket == self.old() {
            return self.in_1x(args);
        }
        let mut command = self.command(args);
        command.env("PHUX_SOCKET", socket);
        command
    }

    pub fn starts_1x(&self) -> Tested {
        let started = self.in_1x(&["server", "--ensure", "--no-seed"]).output()?;
        assert!(started.status.success(), "{started:?}");
        Ok(())
    }

    pub fn phux(&self, args: &[&str]) -> Result<Said, Box<dyn Error>> {
        let output = self.command(args).output()?;
        Ok(Said {
            code: output.status.code(),
            out: String::from_utf8(output.stdout)?,
            err: String::from_utf8(output.stderr)?,
        })
    }

    /// Its person does this at a terminal.
    pub fn at_a_terminal(&self, verb: &str, args: &[&str]) -> PtyAttach {
        self.at_a_terminal_with(&[], verb, args)
    }

    pub fn at_a_terminal_with(&self, env: &[(&str, &str)], verb: &str, args: &[&str]) -> PtyAttach {
        PtyAttach::start_client(verb, args, (100, 24), |_, command| {
            for (name, value) in self.command(&[]).get_envs() {
                command.env(name, value.unwrap_or_default());
            }
            command.env("XDG_CONFIG_HOME", self.home.path().join(".config"));
            for (name, value) in env {
                command.env(name, value);
            }
            command.cwd(self.home.path());
        })
    }

    /// Start one, which is there when this returns.
    pub fn starts(&self, args: &[&str]) -> Result<Child, Box<dyn Error>> {
        let mut command = self.command(&[&["server"], args].concat());
        let child = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        until("a server", || UnixStream::connect(self.socket()).ok());
        Ok(child)
    }

    pub fn stops(&self) -> Tested {
        let said = self.phux(&["server", "stop", "--yes"])?;
        assert_eq!(said.code, Some(0), "{said:?}");
        Ok(())
    }

    pub fn does(&self, args: &[&str]) -> Tested {
        let said = self.phux(args)?;
        assert_eq!(said.code, Some(0), "{said:?}");
        Ok(())
    }

    /// Of this phux, which is a dev build.
    pub fn socket(&self) -> PathBuf {
        self.home.path().join("run/phux-dev/phux2.sock")
    }

    /// The one that a 1.x server has.
    pub fn old(&self) -> PathBuf {
        self.socket().with_file_name("phux.sock")
    }

    pub fn blocks(&self) -> Result<Vec<String>, Box<dyn Error>> {
        let listed = self.phux(&["ls", "--json"])?.json();
        let blocks = listed["blocks"].as_array().ok_or("no blocks")?;
        Ok(blocks.iter().map(|block| block["id"].to_string()).collect())
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        for socket in [self.socket(), self.old()] {
            if socket.exists() {
                let stop = ["server", "stop", "--yes"];
                drop(self.command(&stop).env("PHUX_SOCKET", socket).output());
            }
        }
    }
}

pub fn named(listed: &Value, name: &str) -> bool {
    let sessions = listed["sessions"].as_array();
    sessions.is_some_and(|all| all.iter().any(|one| one["name"] == name))
}

#[test]
fn it_starts_again_with_what_was_there() -> Tested {
    let here = Computer::new()?;
    here.starts(&["--session", "work"])?;
    let blocks = here.blocks()?;
    assert_eq!(blocks.len(), 1);
    here.stops()?;
    assert!(!here.socket().exists(), "nothing is left there");
    here.does(&["server", "--ensure"])?;
    assert_eq!(here.blocks()?, blocks);
    here.does(&["server", "restart"])?;
    assert_eq!(here.blocks()?, blocks);
    assert!(!here.old().exists(), "no 1.x one is ever started for it");
    Ok(())
}

#[test]
fn its_audit_log_is_found() -> Tested {
    let here = Computer::new()?;
    here.starts(&["--session", "work"])?;
    here.does(&["new", "--json", "-s", "other"])?;
    here.does(&["audit", "verify"])?;
    let told = here.phux(&["audit", "tail"])?;
    assert_ne!(told.out, "", "{told:?}");
    Ok(())
}

/// Who is attached then waits for the next one.
#[test]
fn a_restart_says_that_it_comes_back() -> Tested {
    let here = Computer::new()?;
    let mut server = here.starts(&["--session", "work"])?;
    let mut attached = Client::new(&here.socket());
    here.does(&["server", "restart"])?;
    assert_eq!(attached.last_words(), "the server is starting again");
    assert!(server.wait()?.success());
    Ok(())
}

/// Its tasks may outlive it by a moment, and they hold what it had: here the
/// one that would end it after an hour alone.
#[test]
fn where_a_server_ended_the_next_one_starts_at_once() -> Tested {
    let home = tempfile::tempdir()?;
    let ended = || {
        let stop = CancellationToken::new();
        stop.cancel();
        let mut config = plain(home.path().join("two"), stop);
        config.start.alone_for = Some(Duration::from_hours(1));
        serve(config)
    };
    in_this_thread(async {
        ended().await?;
        ended().await
    })?;
    Ok(())
}

/// Not when it only said goodbye: the next command would reach what dies.
#[test]
fn kill_server_waits_for_the_end() -> Tested {
    let here = Computer::new()?;
    let slow = "trap '' HUP TERM; touch slow; while :; do read x || sleep 1; done";
    let mut server = here.starts(&["--session", "work", "--seed-command", slow])?;
    let is_slow = here.home.path().join("slow");
    until("a program that does not go", || {
        is_slow.exists().then_some(())
    });
    here.does(&["kill", "--server"])?;
    assert!(UnixStream::connect(here.socket()).is_err());
    assert!(server.wait()?.success());
    Ok(())
}

/// Its programs go on, the person hears of them, and only the person ends
/// them.
#[test]
fn a_1x_server_is_left_alone_and_named() -> Tested {
    let here = Computer::new()?;
    let old = here.old();
    let old = old.to_str().ok_or("no text")?;
    let counts = "i=0; while :; do i=$((i+1)); echo $i > count; sleep 0.05; done";
    here.starts_1x()?;
    here.does(&["--socket", old, "new", "--json", "-s", "old"])?;
    here.does(&["--socket", old, "send-keys", "old", counts, "Enter"])?;
    let count = || -> Option<u32> {
        let text = std::fs::read_to_string(here.home.path().join("count"));
        text.ok()?.trim().parse().ok()
    };
    let first = until("it counts", count);

    // Before there is one of 2.0 they are not to think that all is gone.
    let said = here.phux(&["ls"])?;
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("1 pane in 1 session"), "{said:?}");
    assert!(said.err.contains(&format!("phux --socket {old} ls")));
    let said = here.phux(&["update", "--after"])?;
    assert!(said.out.contains("1 pane in 1 session"), "{said:?}");
    assert!(said.out.contains(&format!("phux --socket {old} attach")));
    assert!(said.out.contains("phux channel stable"), "{said:?}");

    here.does(&["server", "--ensure"])?;
    let said = here.phux(&["update", "--after"])?.out;
    assert!(said.contains("the 2.0 server that you have"), "{said}");
    assert!(!said.contains("Only in phux 1.x"), "it has it all: {said}");
    let said = here.phux(&["ls"])?;
    assert!(
        said.err.contains("1.x") && said.err.contains("1 pane in 1 session"),
        "{said:?}"
    );
    assert!(
        said.err
            .contains(&format!("phux --socket {old} server stop"))
    );
    let said = here.phux(&["status"])?.out;
    assert!(said.contains("Sessions:  1\n"), "{said}");
    let listed = here.phux(&["status", "--json"])?.json();
    assert_eq!(listed["old_server"]["socket"], old);
    assert_eq!(listed["old_server"]["panes"], 1);
    here.stops()?;
    here.does(&["server", "--ensure"])?;
    until("it still counts", || count().filter(|now| *now > first + 5));

    here.does(&["--socket", old, "server", "stop", "--yes"])?;
    let listed = here.phux(&["status", "--json"])?.json();
    assert!(listed["old_server"].is_null(), "{listed}");
    assert!(here.phux(&["ls"])?.err.is_empty());
    Ok(())
}

/// An update puts another file in the place of the one that it runs.
#[test]
#[cfg(target_os = "linux")]
fn a_1x_server_is_reached_after_two_updates() -> Tested {
    let here = Computer::new()?;
    let old = here.old();
    let old = old.to_str().ok_or("no text")?;
    let bin = here.home.path().join("bin");
    std::fs::create_dir(&bin)?;
    let installed = bin.join("phux");
    std::fs::copy(phux_old_server::program().unwrap(), &installed)?;
    let mut starts = here.runs_1x(&installed, &["server", "--ensure", "--no-seed"]);
    assert!(starts.status()?.success());
    for _ in 0..2 {
        let next = bin.join("next");
        std::fs::copy(built("phux"), &next)?;
        std::fs::rename(&next, &installed)?;
    }
    here.does(&["--socket", old, "new", "--json", "-s", "work"])?;
    // From a pane of the 2.0 server, whose number a pane of the old one has too.
    here.does(&["server", "--ensure"])?;
    let new = here.socket();
    let pane = [
        ("PHUX_SOCKET", new.to_str().ok_or("no text")?),
        ("PHUX_TERMINAL_ID", "1"),
    ];
    let mut person = here.at_a_terminal_with(&pane, "attach", &["--socket", old, "work"]);
    person.await_painted(&["work"], SOON);
    person.send(b"echo is-$((40+2))\r");
    person.await_painted(&["is-42"], SOON);
    person.send(b"\x01d");
    assert!(person.wait_exit(SOON).success(), "{}", person.painted());
    // By words that only 1.x knows.
    here.does(&["--socket", old, "perf", "--json"])?;
    let said = here.phux(&["--socket", old, "server", "stop", "--yes", "--json"])?;
    assert_eq!(said.code, Some(0), "{said:?}");
    assert!(UnixStream::connect(old).is_err());
    here.stops()
}

/// Who sits in a pane of it is told so, as before.
#[test]
fn a_pane_of_a_1x_server_is_still_known_as_one() -> Tested {
    let here = Computer::new()?;
    let old = here.old();
    let old = old.to_str().ok_or("no text")?;
    here.starts_1x()?;
    here.does(&["--socket", old, "new", "--json", "-s", "work"])?;
    let pane = [("PHUX_SOCKET", old), ("PHUX_TERMINAL_ID", "1")];
    let mut person = here.at_a_terminal_with(&pane, "attach", &["work"]);
    person.await_painted(&["one of this server's own panes"], SOON);
    assert!(!person.wait_exit(SOON).success());
    here.does(&["--socket", old, "server", "stop", "--yes"])
}

/// Else it would start itself without end.
#[test]
#[cfg(target_os = "linux")]
fn a_program_that_is_none_of_1x_after_all_says_so() -> Tested {
    let here = Computer::new()?;
    let (old, two) = (here.old(), here.socket());
    let copy = here.home.path().join("phux");
    std::fs::copy(built("phux"), &copy)?;
    let two = two.to_str().ok_or("no text")?;
    let mut starts = here.runs_1x(&copy, &["--socket", two, "server", "--ensure"]);
    assert!(starts.status()?.success());
    // A link by path would be followed to its name.
    std::fs::hard_link(two, &old)?;
    let old = old.to_str().ok_or("no text")?;
    for args in [&["ls"][..], &["server", "stop", "--yes"]] {
        let said = here.phux(&[&["--socket", old], args].concat())?;
        assert_eq!(said.code, Some(1), "{said:?}");
        assert!(said.err.contains("none of 1.x"), "{said:?}");
    }
    std::fs::remove_file(old)?;
    here.stops()
}

#[test]
fn each_socket_has_servers_of_its_own() -> Tested {
    let here = Computer::new()?;
    here.starts(&["--session", "work"])?;
    let blocks = here.blocks()?;
    let other = here.home.path().join("other/phux2.sock");
    let other = other.to_str().ok_or("no text")?;
    here.does(&["--socket", other, "server", "--ensure"])?;
    let theirs = here.phux(&["--socket", other, "ls", "--json"])?.json();
    assert!(!named(&theirs, "work"));
    assert_eq!(here.blocks()?, blocks);
    here.does(&["--socket", other, "server", "stop", "--yes"])
}

#[test]
fn the_same_name_in_two_folders_is_two_servers() -> Tested {
    let here = Computer::new()?;
    let phux = |folder: &str, args: &[&str]| -> Result<Vec<u8>, Box<dyn Error>> {
        let dir = here.home.path().join(folder);
        std::fs::create_dir_all(&dir)?;
        let mut command = here.command(&[&["--socket", "phux2.sock"], args].concat());
        let said = command.current_dir(dir).output()?;
        assert!(said.status.success(), "{said:?}");
        Ok(said.stdout)
    };
    let stop = ["server", "stop", "--yes"];
    phux("a", &["new", "--json", "-s", "work"])?;
    phux("a", &stop)?;
    phux("b", &["server", "--ensure", "--no-seed"])?;
    let theirs = serde_json::from_slice(&phux("b", &["ls", "--json"])?)?;
    phux("b", &stop)?;
    assert!(!named(&theirs, "work"));
    // And each finds its own again.
    phux("a", &["server", "--ensure", "--no-seed"])?;
    let own = serde_json::from_slice(&phux("a", &["ls", "--json"])?)?;
    phux("a", &stop)?;
    assert!(named(&own, "work"));
    Ok(())
}

#[test]
fn two_at_once_are_one_and_a_second_is_refused() -> Tested {
    let here = Computer::new()?;
    here.starts(&["--no-seed"])?;
    here.stops()?;
    let ensure = || here.command(&["server", "--ensure"]).spawn();
    let mut both = [ensure()?, ensure()?];
    for one in &mut both {
        assert!(one.wait()?.success());
    }
    let blocks = here.blocks()?;
    let second = here.phux(&["server"])?;
    assert_ne!(second.code, Some(0), "{second:?}");
    assert!(second.err.contains("already"), "{second:?}");
    assert_eq!(here.blocks()?, blocks, "the first goes on");
    Ok(())
}

/// A shell was there because the person wants one there. What it is not known
/// to be safe to do twice, and what ended by itself, stays as it is.
#[test]
fn shells_that_ended_with_the_server_start_again() -> Tested {
    let here = Computer::new()?;
    here.starts(&["--no-seed"])?;
    let mut client = Client::new(&here.socket());
    let work = session(&mut client, "work");
    let mut open = |opening| {
        let mut opening: phux_client_core::blocks::Opening = opening;
        opening.block.on_end = OnEnd::Keep;
        made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))))
    };
    let (goes_on, is_over) = (open(shell()), open(shell()));
    let command = open(crate::life::command(&["/bin/cat"]));
    for block in [goes_on, is_over, command] {
        client.until("it runs", |client| {
            state(client, block) == Some(RunState::Running)
        });
    }
    let listed = here.phux(&["ls", "--json"])?.json();
    let blocks = listed["blocks"].as_array().ok_or("no blocks")?;
    let is = |one: &&Value| one["id"] == is_over.to_string();
    let at = blocks.iter().find(is).ok_or("it is not listed")?["at"].clone();
    here.does(&[
        "send-keys",
        at.as_str().ok_or("no number")?,
        "exit",
        "Enter",
    ])?;
    client.until("it ended", |client| {
        state(client, is_over) == Some(RunState::Ended)
    });
    drop(client);

    here.does(&["server", "restart"])?;
    let mut client = Client::new(&here.socket());
    client.watch(work);
    client.until("the shell again", |client| {
        state(client, goes_on) == Some(RunState::Running)
    });
    assert_eq!(state(&client, is_over), Some(RunState::Ended));
    assert_eq!(state(&client, command), Some(RunState::Ended));
    Ok(())
}

/// The program that takes over knows what it is and where, and starts nothing
/// a second time.
#[test]
fn it_is_replaced_while_its_programs_run() -> Tested {
    let here = Computer::new()?;
    let mut server = here.starts(&["--session", "work"])?;
    let blocks = here.blocks()?;
    until("a program there finds phux", || {
        let shown = here.phux(&["run", "work", "phux", "version"]).ok()?;
        shown.out.contains(env!("CARGO_PKG_VERSION")).then_some(())
    });
    here.does(&["send-keys", "work", "x=still; echo $x-", "Enter"])?;
    for _ in 0..2 {
        here.does(&["upgrade", "--json"])?;
        assert_eq!(here.blocks()?, blocks);
        here.does(&["send-keys", "work", "echo $x-here", "Enter"])?;
        until("the same shell", || {
            let shown = here.phux(&["snapshot", "work"]).ok()?;
            shown
                .out
                .lines()
                .any(|line| line == "still-here")
                .then_some(())
        });
        here.does(&["send-keys", "work", "clear", "Enter"])?;
        assert!(server.try_wait()?.is_none(), "it is the same process");
    }
    here.stops()?;
    assert!(server.wait()?.success());
    Ok(())
}

#[test]
fn it_ends_when_nobody_was_there_for_so_long() -> Tested {
    let here = Computer::new()?;
    let mut server = here.starts(&["--exit-after-idle", "1s"])?;
    let client = Client::new(&here.socket());
    let left = std::time::Instant::now();
    while left.elapsed() < std::time::Duration::from_millis(1_500) {
        assert!(server.try_wait()?.is_none(), "someone is there");
        std::thread::yield_now();
    }
    drop(client);
    assert!(until("it ended", || server.try_wait().ok()?).success());
    Ok(())
}

/// Who asks to be reached from elsewhere must not believe that they are. But a
/// service that did so before still brings the sessions back.
#[test]
fn what_it_can_not_do_yet_is_said() -> Tested {
    let here = Computer::new()?;
    let args = ["server", "--autosave", "/nowhere"];
    let refused = here.phux(&args)?;
    assert_eq!(refused.code, Some(2), "{refused:?}");
    assert!(refused.err.contains("--autosave"), "{refused:?}");
    assert!(here.socket().symlink_metadata().is_err());

    let mut service = here.command(&args);
    let mut service = service
        .env("PHUX_SERVICE_MANAGED", "1")
        .stderr(Stdio::null())
        .spawn()?;
    until("a server", || UnixStream::connect(here.socket()).ok());
    here.stops()?;
    assert!(service.wait()?.success());
    Ok(())
}

/// The service that is installed for its socket starts one of 2.0, and an
/// update leaves it the process that systemd watches.
#[cfg(target_os = "linux")]
#[test]
fn its_service_starts_it_and_outlasts_an_update() -> Tested {
    let here = Computer::new()?;
    let unit = here.phux(&["service", "install", "--print"])?;
    assert_eq!(unit.code, Some(0), "{unit:?}");
    let says = |key: &'static str| {
        unit.out
            .lines()
            .filter_map(move |line| line.strip_prefix(key))
    };
    let starts = says("ExecStart=").next().ok_or("no program")?;
    let mut service = Command::new("/bin/sh");
    let set = says("Environment=").filter_map(|set| set.trim_matches('"').split_once('='));
    service
        .env_clear()
        .env("HOME", here.home.path())
        // As systemd sets it.
        .env("XDG_RUNTIME_DIR", here.home.path().join("run"))
        .env("PATH", "/usr/bin:/bin:/run/current-system/sw/bin")
        .envs(set)
        .args(["-c", &format!("exec {starts}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut service = service.spawn()?;
    until("a server", || UnixStream::connect(here.socket()).ok());

    let status = || Ok::<_, Box<dyn Error>>(here.phux(&["status", "--json"])?.json());
    assert_eq!(status()?["protocol"]["major"], 2);
    here.does(&["new", "--json", "-s", "work", "--", "cat"])?;
    let before = here.blocks()?;
    here.does(&["upgrade"])?;
    assert_eq!(status()?["pid"], service.id());
    assert_eq!(here.blocks()?, before);
    here.stops()?;
    assert!(service.wait()?.success());
    Ok(())
}
