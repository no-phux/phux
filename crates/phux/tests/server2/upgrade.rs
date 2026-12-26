//! A server is replaced by the program that is installed now, and what runs
//! in it goes on.

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use phux_client_core::blocks::{Ask, OpenTab, Request};
use phux_core::block::{BlockKey, OnEnd, RunState};
use phux_protocol::v2::terminal::older_bytes;

use crate::cli::{phux, shows, with};
use crate::client::Client;
use crate::crossing::{Crossing, asks, counts, listens, nothing_is_lost};
use crate::life::{command, made, session, state};
use crate::person::configure;
use crate::server::{Server, built, runs, until};

type Tested = Result<(), Box<dyn Error>>;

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

/// Put a program where the server's own is, as an update does.
fn install(at: &Path, program: impl FnOnce(&Path) -> std::io::Result<()>) -> std::io::Result<()> {
    let new = at.with_extension("new");
    program(&new)?;
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(new, at)
}

/// The server goes on as it was, and so does what runs in it.
#[test]
fn a_program_that_can_not_run_replaces_nothing() -> Tested {
    let home = tempfile::tempdir()?;
    let installed = home.path().join("phux2-server");
    install(&installed, |at| {
        std::fs::copy(built("phux2-server"), at).map(|_| ())
    })?;
    let server = Server::run_by(home, &installed);
    let at = with(&server, "work", &["cat"]);
    let bad = [
        "exit 3",
        // It says of itself what it should, and can't go on from anything.
        "[ -z \"$PHUX_PROBE_BUILD_KIND\" ] || echo dev; [ -z \"$PHUX_PROBE_UPGRADE_BLOB\" ]",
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

/// A build from before engines were carried would draw their bytes. It says that
/// it can go on, but not from an engine, so it is given pictures.
#[test]
fn a_program_that_reads_no_engines_gets_pictures() -> Tested {
    let home = tempfile::tempdir()?;
    let installed = home.path().join("phux2-server");
    install(&installed, |at| {
        std::fs::copy(built("phux2-server"), at).map(|_| ())
    })?;
    let server = Server::run_by(home, &installed);
    let at = with(&server, "work", &["/bin/sh", "-c", "echo drawn; exec cat"]);
    shows(&server, &at, "drawn");
    let got = server.home.path().join("got");
    // It refuses the second one, as it could not run.
    let older = format!(
        "[ -z \"$PHUX_PROBE_BUILD_KIND\" ] || echo dev; [ -n \"$PHUX_PROBE_UPGRADE_BLOB\" ] || exit 0; \
         if [ -e '{0}' ]; then cat >> '{0}'; exit 1; fi; cat > '{0}'; echo upgrade-blob-readable",
        got.display(),
    );
    install(&installed, |at| {
        std::fs::write(at, format!("#!/bin/sh\n{older}\n"))
    })?;
    assert_eq!(phux(&server, &["upgrade"]).code, Some(2));
    let got = std::fs::read(&got)?;
    let got = String::from_utf8_lossy(&got);
    let files: Vec<_> = got.split("\"whole\":").skip(1).collect();
    let [engine, picture] = files[..] else {
        return Err(format!("{} files", files.len()).into());
    };
    assert!(!engine.starts_with("0,") && picture.starts_with("0,"));
    assert!(picture.contains("drawn"));
    phux(&server, &["send-keys", &at, "still here", "Enter"]);
    shows(&server, &at, "still here\nstill here");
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
