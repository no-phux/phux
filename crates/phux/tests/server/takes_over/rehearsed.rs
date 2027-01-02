//! What another program does first is done by a process that has nothing to
//! lose, so a crash there ends no terminal.

use super::{Site, Tested, blocks};
use crate::cli::{phux, shows, with};
use crate::server::{Server, until};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// What the process of the server started and waits for, that runs the program
/// it is itself.
fn rehearsal(server: u32) -> Option<u32> {
    let all = std::fs::read_dir("/proc").ok()?.flatten();
    let mut pids = all.filter_map(|one| one.file_name().to_str()?.parse::<u32>().ok());
    pids.find(|pid| {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let after = stat.rsplit(')').next().unwrap_or_default();
        let is_child = after.split_whitespace().nth(1) == Some(&server.to_string());
        let args = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        is_child && args.ends_with(b"/exe\0--version\0")
    })
}

/// It crashes at each step, and at the last one something else kills it.
#[test]
fn a_crash_before_anything_is_done_ends_nothing() -> Tested {
    let Some(site) = Site::new("")? else {
        return Ok(());
    };
    let at = with(&site.server, "work", &["cat"]);
    site.update(true)?;
    let before = blocks(&site);
    for step in [
        "read there dies",
        "built there dies",
        "tried there dies",
        "screen 0 traps",
    ] {
        site.stops(step)?;
        site.upgrade_in_vain();
        assert!(!site.is_the_new_one(), "{step}");
        phux(&site.server, &["send-keys", &at, step, "Enter"]).ok();
        shows(&site.server, &at, step);
        assert_eq!(blocks(&site), before, "{step}");
        assert_eq!(left_over(&site)?, [""; 0], "{step}");
    }
    Ok(())
}

/// It could not close, unlock, write or type anything.
#[test]
fn who_tries_it_first_has_nothing_of_the_server() -> Tested {
    let Some(site) = Site::new("")? else {
        return Ok(());
    };
    let at = with(&site.server, "work", &["cat"]);
    site.update(true)?;
    site.stops("tried there hangs")?;
    std::thread::scope(|scope| -> Tested {
        let upgrade = scope.spawn(|| site.upgrade_in_vain());
        let copies = site.server.dir().join("backups/v2.sqlite3");
        let pid = until("it tries", || {
            let has_copy = std::fs::read_dir(&copies)
                .ok()?
                .flatten()
                .any(|one| one.file_name().to_string_lossy().starts_with(".trying-"));
            rehearsal(site.server.pid()).filter(|_| has_copy)
        });
        let open = std::fs::read_dir(format!("/proc/{pid}/fd"))?.flatten();
        let open: Vec<PathBuf> = open
            .filter_map(|one| std::fs::read_link(one.path()).ok())
            .collect();
        let is_harmless = |path: &PathBuf| {
            // SQLite opens the folder of the copy for a moment, to sync it.
            if *path == copies {
                return true;
            }
            let path = path.to_string_lossy();
            path.contains(".trying-")
                || path.contains(".back")
                || path.starts_with("pipe:")
                || path.starts_with("anon_inode:")
                || path == "/dev/null"
        };
        assert!(open.iter().all(is_harmless), "{open:?}");
        let killed = nix::unistd::Pid::from_raw(i32::try_from(pid)?);
        nix::sys::signal::kill(killed, nix::sys::signal::Signal::SIGKILL)?;
        upgrade.join().map_err(|_| "the upgrade")?;
        Ok(())
    })?;
    phux(&site.server, &["send-keys", &at, "still here", "Enter"]).ok();
    shows(&site.server, &at, "still here");
    Ok(())
}

/// What a program leaves that is killed while it tries something: copies of the
/// store, and what the terminals showed.
fn left_over(site: &Site) -> std::io::Result<Vec<String>> {
    let copies = std::fs::read_dir(site.server.dir().join("backups/v2.sqlite3"))?;
    let names = copies.flatten().map(|one| one.file_name());
    let names = names.map(|name| name.to_string_lossy().into_owned());
    let mut left: Vec<String> = names.filter(|name| name.starts_with(".trying-")).collect();
    let asked_with = site.server.beside("sock.back");
    left.extend(
        asked_with
            .exists()
            .then(|| asked_with.display().to_string()),
    );
    Ok(left)
}

/// After that only a crash of the process itself is left. It ends the programs,
/// and nothing else: the next start has all sessions, and clears away what was
/// tried. So it is in the place of the one in Rust, and in that of itself.
#[test]
fn a_crash_of_the_server_itself_leaves_its_store_whole() -> Tested {
    for step in ["read", "copied", "tried", "store", "opened"] {
        let Some(mut site) = Site::new("")? else {
            return Ok(());
        };
        with(&site.server, "work", &["cat"]);
        site.update(true)?;
        let before = blocks(&site);
        for of in ["Rust", "itself"] {
            site.stops(&format!("{step} dies"))?;
            phux(&site.server, &["upgrade"]);
            assert!(!site.server.end().success(), "{step}, {of}");
            site.stops("")?;
            let home = std::mem::replace(&mut site.server.home, tempfile::tempdir()?);
            site.server = Server::run_by(home, &site.installed);
            assert_eq!(blocks(&site), before, "{step}, {of}");
            assert_eq!(left_over(&site)?, [""; 0], "{step}, {of}");
        }
    }
    Ok(())
}

/// The next try would take as long and end the same way.
#[test]
fn nobody_waits_twice_for_one_that_hangs() -> Tested {
    for step in ["tried there hangs", "opened hangs"] {
        let Some(site) = Site::new("")? else {
            return Ok(());
        };
        let at = with(&site.server, "work", &["cat"]);
        site.update(true)?;
        site.stops(step)?;
        site.upgrade_in_vain();
        let began = Instant::now();
        let said = phux(&site.server, &["upgrade"]);
        assert!(began.elapsed() < Duration::from_secs(10), "{step}");
        assert_eq!(said.code, Some(2), "{step}: {said:?}");
        assert!(!site.is_the_new_one(), "{step}");
        phux(&site.server, &["send-keys", &at, "still here", "Enter"]).ok();
        shows(&site.server, &at, "still here");
    }
    Ok(())
}
