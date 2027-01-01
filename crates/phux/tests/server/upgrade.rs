//! A server is replaced by the program that is installed now, and what runs
//! in it goes on.

use std::error::Error;
use std::fs::File;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use phux_client_core::blocks::{Ask, OpenTab, Request};
use phux_core::block::{BlockKey, OnEnd, RunState};
use phux_protocol::v2::terminal::older_bytes;

use crate::cli::{phux, shows, with};
use crate::client::Client;
use crate::crossing::{Crossing, asks, counts, listens, nothing_is_lost};
use crate::life::{command, made, session, state};
use crate::person::configure;
use crate::server::{Server, runs, serving, until};

mod awake;
#[cfg(target_os = "linux")]
mod script;

type Tested = Result<(), Box<dyn Error>>;

mod awake;

fn upgrade(server: &Server) {
    let said = phux(server, &["upgrade", "--json"]);
    assert_eq!(said.code, Some(0), "{said:?}");
}

/// Everything it wrote that is still there, without what is not a number.
fn counted(server: &Server, at: &str) -> Vec<u64> {
    let said = phux(server, &["snapshot", "--scrollback", at]);
    let lines = said.out.lines().filter_map(|line| line.trim().parse().ok());
    lines.collect()
}

/// It writes all the time, and not one line is missing or there twice.
#[test]
fn a_program_that_counts_does_not_notice() -> Tested {
    let server = Server::new();
    let counts = "echo $$ > pid; i=0; while :; do i=$((i+1)); echo $i; sleep 0.002; done";
    let at = with(&server, "work", &["/bin/sh", "-c", counts]);
    until("it counts", || {
        (counted(&server, &at).len() > 50).then_some(())
    });
    let pid = std::fs::read_to_string(server.home.path().join("pid"))?;
    let pid: u32 = pid.trim().parse()?;
    for _ in 0..3 {
        let before = counted(&server, &at).len();
        upgrade(&server);
        let after = until("it goes on", || {
            let after = counted(&server, &at);
            (after.len() > before + 50).then_some(after)
        });
        let first = *after.first().ok_or("nothing")?;
        let all: Vec<_> = (first..).take(after.len()).collect();
        assert_eq!(after, all);
        assert!(runs(pid), "it is the same process");
    }
    Ok(())
}

/// Where the lock of its store is.
fn store_lock(server: &Server) -> Result<PathBuf, Box<dyn Error>> {
    let mut files = std::fs::read_dir(server.dir())?.flatten();
    let lock = files.find(|file| file.path().extension().is_some_and(|end| end == "lock"));
    Ok(lock.ok_or("no lock")?.path())
}

/// Another server that starts just then would write the same store.
#[test]
fn nobody_gets_its_store_meanwhile() -> Tested {
    let mut server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let lock = File::open(store_lock(&server)?)?;
    // It has it as soon as the lock is free, for however short a time.
    let waits = std::thread::spawn(move || lock.lock());
    for _ in 0..3 {
        upgrade(&server);
        assert!(!waits.is_finished(), "it had the store");
    }
    phux(&server, &["send-keys", &at, "still here", "Enter"]).ok();
    shows(&server, &at, "still here");
    assert!(server.end().success());
    waits.join().map_err(|_| "it did not wait")??;
    Ok(())
}

/// What the server was just starting has a copy of the lock of its store, until it
/// runs its own program. However long that takes, the server does not wait for it.
#[cfg(target_os = "linux")]
#[test]
fn a_copy_of_its_lock_is_not_in_its_way() -> Tested {
    use rustix::process::{Pid, PidfdFlags, PidfdGetfdFlags, pidfd_getfd, pidfd_open};

    let mut server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let path = store_lock(&server)?.canonicalize()?;
    let mut open = std::fs::read_dir(format!("/proc/{}/fd", server.pid()))?.flatten();
    let fd = open.find(|fd| std::fs::read_link(fd.path()).is_ok_and(|to| to == path));
    let fd = fd.ok_or("it has no lock")?.file_name();
    let fd = fd.to_str().ok_or("no number")?.parse()?;
    let pid = Pid::from_raw(server.pid().try_into()?).ok_or("no process")?;
    let process = pidfd_open(pid, PidfdFlags::empty())?;
    let copy = pidfd_getfd(process, fd, PidfdGetfdFlags::empty())?;

    upgrade(&server);
    phux(&server, &["send-keys", &at, "still here", "Enter"]).ok();
    shows(&server, &at, "still here");
    // The next server finds it free, copy or not.
    server.restart();
    drop(copy);
    Ok(())
}

/// macOS decides what a process may read when it starts, and it is the same
/// process after an update. Elsewhere there is nothing to decide.
#[test]
fn it_says_what_macos_lets_it_do_since_it_began() -> Tested {
    let server = Server::new();
    let held = || phux(&server, &["server", "permissions", "--json"]).json();
    let began_with = || {
        let held = held();
        let rows = held["permissions"].as_array().cloned().unwrap_or_default();
        let services: Vec<_> = rows.iter().map(|row| row["service"].clone()).collect();
        let all = ["full_disk_access", "screen_recording", "accessibility"];
        assert_eq!(services, all, "{held}");
        let began_with: Vec<_> = rows.iter().map(|row| row["at_start"].clone()).collect();
        assert_eq!(began_with[0].is_string(), cfg!(target_os = "macos"));
        began_with
    };
    if cfg!(target_os = "macos") {
        until("it has asked", || {
            held()["permissions"][0]["at_start"]
                .is_string()
                .then_some(())
        });
    }
    let before = began_with();
    upgrade(&server);
    assert_eq!(began_with(), before);

    let said = phux(&server, &["doctor", "--json"]).json();
    let checks = said["checks"].as_array().ok_or("no checks")?;
    let told = checks.iter().any(|check| check["name"] == "permissions");
    assert_eq!(told, cfg!(target_os = "macos"), "{checks:?}");
    Ok(())
}

/// A server that is updated for a year runs out of nothing.
#[cfg(target_os = "linux")]
#[test]
fn it_leaves_no_file_open() -> Tested {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    upgrade(&server);
    let pid = phux(&server, &["status", "--json"]).json()["pid"].to_string();
    let open = || std::fs::read_dir(format!("/proc/{pid}/fd")).map(Iterator::count);
    let before = open()?;
    for _ in 0..5 {
        upgrade(&server);
    }
    until("as few as before", || {
        (open().ok()? <= before).then_some(())
    });
    Ok(())
}

/// What stood in the line is there, and the rest of it goes to the same
/// program. So does what is typed while the server is being replaced.
#[test]
fn a_line_half_written_is_finished_after_it() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    phux(&server, &["send-keys", &at, "half"]);
    shows(&server, &at, "half");
    upgrade(&server);
    phux(&server, &["send-keys", &at, " a line", "Enter"]);
    shows(&server, &at, "half a line\nhalf a line");
}

/// Someone who does not hang up at the goodbye, and types until the server
/// takes no more. What it took is there, all of it and once.
#[test]
fn what_is_typed_until_the_very_end_arrives() -> Tested {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let script = "stty -echo; echo ready; exec cat > got";
    let opening = command(&["/bin/sh", "-c", script]);
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    let path = server.home.path().join("got");
    let got = || std::fs::read_to_string(&path).unwrap_or_default();
    let took = std::thread::scope(|scope| {
        let types = scope.spawn(|| {
            let took = (1..).take_while(|line| {
                // So many are on their way, and no more than a terminal holds.
                until("the program reads", || {
                    (got().lines().count() + 100 > *line).then_some(())
                });
                client.still_types(view, &format!("{line}\n"))
            });
            took.count()
        });
        until("it is typed", || (!got().is_empty()).then_some(()));
        upgrade(&server);
        types.join()
    });
    let took = took.map_err(|_| "it did not type")?;
    let lines: Vec<_> = (1..=took).map(|line| line.to_string()).collect();
    let lines = lines.join("\n") + "\n";
    until("all of it", || (got().len() >= lines.len()).then_some(()));
    assert_eq!(got(), lines);
    Ok(())
}

/// What a program left that ended before it, with its old lines.
#[test]
fn an_ended_program_is_still_to_be_seen() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let mut opening = command(&["/bin/sh", "-c", "echo oldest; seq 1 12000; echo newest"]);
    opening.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    client.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    for _ in 0..2 {
        upgrade(&server);
        let mut client = Client::new(&server.socket());
        let usual = client.open_view(block, Some((80, 24)));
        client.shows(usual, "newest");
        assert!(!client.views[&usual].text().contains("oldest"));
        let whole = client.open_view_with(block, Some((80, 24)), Some(older_bytes(0)));
        client.shows(whole, "newest");
        client.shows(whole, "oldest");
        let screen = phux(&server, &["snapshot", "work"]);
        assert!(screen.out.contains("newest"), "{screen:?}");
    }
}

/// Ten times over, with programs that write, listen and ask without a pause:
/// the same as a 1.x server is held to.
#[test]
fn nothing_is_lost_over_ten_of_them() -> Tested {
    let home = tempfile::tempdir()?;
    let keeps = "[defaults]\nshell = \"/bin/sh\"\nhistory-bytes = 67108864\n";
    configure(home.path(), keeps)?;
    let server = Server::at(home);
    let dir = tempfile::tempdir()?;
    let sh = |name: &str, text: String| with(&server, name, &["bash", "-c", &text]);
    let counting = sh("counts", counts(dir.path()));
    let listening = sh("listens", listens(dir.path()));
    sh("asks", asks(dir.path()));
    let types = |text: &str| {
        let args = if text.contains('\n') {
            vec!["paste", "--submit", &listening, text]
        } else {
            vec!["send-keys", &listening, text, "Space", "Enter"]
        };
        phux(&server, &args).code == Some(0)
    };
    let crossing = Crossing {
        upgrade: &|| upgrade(&server),
        rows: &|| phux(&server, &["snapshot", &counting, "--scrollback"]).out,
        types: &types,
    };
    nothing_is_lost(&crossing, dir.path());
    Ok(())
}

fn asked(client: &Client, block: BlockKey) -> Option<Ask> {
    let live = client.mirror.view()?.live_of(block)?;
    live.asks.first().cloned()
}

/// It is still the same question, and is over when its program says so.
#[test]
fn an_open_question_stays_open() -> Tested {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let script = "printf '\\033]2;phux-ask[go]:Go on??s=yes|no\\033\\\\'; read go; \
         printf '\\033]2;done\\033\\\\'; exec cat";
    let opening = command(&["/bin/sh", "-c", script]);
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    client.until("a question", |client| asked(client, block).is_some());
    let before = asked(&client, block).ok_or("no question")?;
    drop(client);

    upgrade(&server);
    let mut client = Client::new(&server.socket());
    client.watch(work);
    client.until("the question again", |client| {
        asked(client, block).is_some()
    });
    let after = asked(&client, block).ok_or("no question")?;
    assert_eq!((after.id, after.title), (before.id, before.title));
    phux(&server, &["send-keys", "work", "Enter"]);
    client.until("no question", |client| asked(client, block).is_none());
    Ok(())
}

/// Put a program where the server's own is, as an update does. Below `target` it
/// is a development build, which touches nothing of who uses phux.
fn install(at: &Path, program: impl FnOnce(&Path) -> std::io::Result<()>) -> std::io::Result<()> {
    std::fs::create_dir_all(at.parent().expect("a folder"))?;
    let new = at.with_extension("new");
    program(&new)?;
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(new, at)
}

/// The server goes on as it was, and so does what runs in it.
#[test]
fn a_program_that_can_not_run_replaces_nothing() -> Tested {
    let home = tempfile::tempdir()?;
    let installed = home.path().join("target/phux");
    install(&installed, |at| std::fs::copy(serving(), at).map(|_| ()))?;
    let server = Server::run_by(home, &installed);
    let at = with(&server, "work", &["cat"]);
    let bad = [
        "exit 3",
        // It says of itself what it should, and can't go on from anything.
        "[ -z \"$PHUX_PROBE_BUILD_KIND\" ] || echo local; [ -z \"$PHUX_PROBE_UPGRADE_BLOB\" ]",
    ];
    for (bad, word) in bad.into_iter().zip(["first", "second"]) {
        install(&installed, |at| {
            std::fs::write(at, format!("#!/bin/sh\n{bad}\n"))
        })?;
        let said = phux(&server, &["upgrade"]);
        assert_eq!(said.code, Some(2), "{said:?}");
        phux(&server, &["send-keys", &at, word, "Enter"]);
        shows(&server, &at, &format!("{word}\n{word}"));
    }
    Ok(())
}

/// One that can't read the engines is asked again, with pictures. When it can't
/// read those either, everything goes on as it was.
#[test]
fn a_program_with_another_engine_gets_pictures() -> Tested {
    let home = tempfile::tempdir()?;
    let installed = home.path().join("target/phux");
    install(&installed, |at| std::fs::copy(serving(), at).map(|_| ()))?;
    let server = Server::run_by(home, &installed);
    let at = with(&server, "work", &["/bin/sh", "-c", "echo drawn; exec cat"]);
    shows(&server, &at, "drawn");
    let got = server.home.path().join("got");
    let reads_none = format!(
        "[ -z \"$PHUX_PROBE_BUILD_KIND\" ] || echo local; [ -n \"$PHUX_PROBE_UPGRADE_BLOB\" ] || exit 0; \
         cat >> '{}'; exit 1",
        got.display(),
    );
    install(&installed, |at| {
        std::fs::write(at, format!("#!/bin/sh\n{reads_none}\n"))
    })?;
    assert_eq!(phux(&server, &["upgrade"]).code, Some(2));
    let got = std::fs::read(&got)?;
    let got = String::from_utf8_lossy(&got);
    let files: Vec<_> = got.split("phux2 handover/").skip(1).collect();
    let [engine, picture] = files[..] else {
        return Err(format!("{} files", files.len()).into());
    };
    assert!(engine.starts_with("2\n") && picture.starts_with("1\n"));
    assert!(picture.contains("drawn") && picture.contains("\"copy\":null"));
    phux(&server, &["send-keys", &at, "still here", "Enter"]);
    shows(&server, &at, "still here\nstill here");
    Ok(())
}

/// A new program that can not take over becomes the one before, which an update
/// keeps in a folder of its own. Nobody is told then that the new one serves.
#[test]
fn a_server_that_went_on_with_the_old_program_says_so() -> Tested {
    let home = tempfile::tempdir()?;
    let kept = home.path().join("target/.phux-update-backup/phux");
    install(&kept, |at| std::fs::copy(serving(), at).map(|_| ()))?;
    let server = Server::run_by(home, &kept);
    let at = with(&server, "work", &["cat"]);
    let said = phux(&server, &["upgrade"]);
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("went on with the old one"), "{said:?}");
    assert!(said.err.contains("nothing was lost"), "{said:?}");
    let said = phux(&server, &["upgrade", "--json"]);
    assert_eq!(said.code, Some(2), "{said:?}");
    let told: serde_json::Value = serde_json::from_str(&said.out)?;
    assert_eq!(told["result"], "went_back", "{told}");
    assert!(told["detail"].is_string() && told["version"].is_string());
    phux(&server, &["send-keys", &at, "still here", "Enter"]).ok();
    shows(&server, &at, "still here");
    Ok(())
}

/// What can't go on is named before anything happens, and goes on when that is
/// not wanted.
#[test]
fn a_block_that_would_end_is_named_and_does_not() -> Tested {
    let server = Server::new();
    let script = "stty raw -echo; echo ready; until test -e go; do sleep 0.05; done; \
         exec cat > got";
    let at = with(&server, "work", &["/bin/sh", "-c", script]);
    shows(&server, &at, "ready");
    // Whoever pastes gives up waiting, and the server does not.
    let many = "x".repeat(100_000);
    phux(&server, &["paste", &at, &many]);
    let said = phux(&server, &["upgrade"]);
    assert_eq!(said.code, Some(2), "{said:?}");
    let why = format!("it would end {at} (its program does not read what was typed)");
    assert!(said.err.contains(&why), "{said:?}");
    let at = |name: &str| server.home.path().join(name);
    std::fs::write(at("go"), "")?;
    until("all of it", || {
        let got = std::fs::read(at("got")).ok()?;
        (got.len() == many.len()).then_some(())
    });
    upgrade(&server);
    Ok(())
}

/// Whoever types with the command line meanwhile never hears of it: each
/// line is there, once.
#[test]
fn a_key_that_meets_an_upgrade_is_sent_again() -> Tested {
    let server = Server::new();
    let dir = tempfile::tempdir()?;
    let lines = dir.path().join("lines");
    let keeps = format!("exec cat > '{}'", lines.display());
    let at = with(&server, "work", &["/bin/sh", "-c", &keeps]);
    let is_over = std::sync::atomic::AtomicBool::new(false);
    let sent = std::thread::scope(|scope| {
        let typing = scope.spawn(|| {
            let mut sent = 0;
            while !is_over.load(std::sync::atomic::Ordering::Relaxed) {
                sent += 1;
                let said = phux(&server, &["send-keys", &at, &sent.to_string(), "Enter"]);
                assert_eq!(said.code, Some(0), "{said:?}");
            }
            sent
        });
        for _ in 0..8 {
            upgrade(&server);
        }
        is_over.store(true, std::sync::atomic::Ordering::Relaxed);
        typing.join().unwrap()
    });
    let all: Vec<_> = (1..=sent).map(|n: u32| n.to_string()).collect();
    until("all of it is there", || {
        let there = std::fs::read_to_string(&lines).ok()?;
        (there.lines().count() >= all.len()).then_some(())
    });
    let there = std::fs::read_to_string(&lines)?;
    assert_eq!(there.lines().collect::<Vec<_>>(), all);
    Ok(())
}

/// Its picture has one screen and few of the modes. The engine has all.
#[test]
fn an_editor_leaves_the_screen_that_was_beneath_it() {
    let server = Server::new();
    let script = "stty raw -echo; printf 'beneath\\033[?1049h\\033[Habove\\033[?2004h'; \
                  read -r x; printf '\\033[?1049l'; cat -v";
    let at = with(&server, "work", &["/usr/bin/env", "bash", "-c", script]);
    shows(&server, &at, "above");
    for _ in 0..2 {
        upgrade(&server);
        shows(&server, &at, "above");
    }
    phux(&server, &["send-keys", &at, "C-j"]).ok();
    shows(&server, &at, "beneath");
    phux(&server, &["send-keys", &at, "two\nlines", "Enter"]).ok();
    shows(&server, &at, "^[[200~two");
}
