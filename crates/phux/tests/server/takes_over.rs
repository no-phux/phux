//! Another program takes the place of this server while everything runs, the one
//! that `just server-judge` judges. Whatever stops it there, all goes on.
//!
//! It stops at a step that a file beside the socket names, in a development build
//! alone (`blood/server/takeover.blood`).

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::cli::{phux, shows, with};
use crate::crossing::{Crossing, asks, counts, listens, nothing_is_lost};
use crate::devices::dials;
use crate::guests::Host;
use crate::line::Computer;
use crate::person::configure;
use crate::server::{Server, program_at, until, until_within};

type Tested = Result<(), Box<dyn Error>>;

/// Each step until the store itself is open.
const STEPS: [&str; 7] = [
    "read", "built", "copied", "tried", "edge", "store", "opened",
];

/// The server of this repository in Rust, and where it is installed.
struct Site {
    server: Server,
    installed: PathBuf,
    new: PathBuf,
}

/// The phux of this repository, in a folder of a name that makes it a
/// development build.
fn install(home: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let installed = home.join("target/phux");
    std::fs::create_dir(home.join("target"))?;
    let built = ["CARGO", "NEXTEST"].map(|by| format!("{by}_BIN_EXE_phux"));
    let built = built.iter().find_map(std::env::var_os).ok_or("no phux")?;
    std::fs::copy(built, &installed)?;
    Ok(installed)
}

impl Site {
    /// `None` when no other server is judged.
    fn new(config: &str) -> Result<Option<Self>, Box<dyn Error>> {
        let Some(new) = std::env::var_os("PHUX_TEST_SERVER").map(PathBuf::from) else {
            return Ok(None);
        };
        let home = tempfile::tempdir()?;
        configure(home.path(), config)?;
        let installed = install(home.path())?;
        let server = Server::run_by(home, &installed);
        Ok(Some(Self {
            server,
            installed,
            new,
        }))
    }

    /// Install the other one, as `phux update` does.
    fn update(&self, keeps_old: bool) -> std::io::Result<()> {
        if keeps_old {
            let before = self.installed.with_file_name(".phux-update-backup");
            std::fs::create_dir_all(&before)?;
            std::fs::copy(&self.installed, before.join("phux"))?;
        }
        // A `phux` of this build has the other one serve that lies beside it.
        let beside = self.installed.with_file_name("phux-test-server");
        std::fs::copy(&self.new, beside).map(|_| ())
    }

    /// The one that is kept takes so long to say that it can go on.
    fn old_is_slow(&self, secs: u32) -> std::io::Result<()> {
        let kept = self.installed.with_file_name(".phux-update-backup");
        let real = kept.join("real");
        std::fs::create_dir(&real)?;
        std::fs::rename(kept.join("phux"), real.join("phux"))?;
        let waits = if secs > 30 { "exec sleep" } else { "sleep" };
        let script = format!(
            "#!/bin/sh\n[ -z \"$PHUX_PROBE_UPGRADE_BLOB\" ] || {waits} {secs}\nexec '{}' \"$@\"\n",
            real.join("phux").display(),
        );
        std::fs::write(kept.join("phux"), script)?;
        std::fs::set_permissions(kept.join("phux"), std::fs::Permissions::from_mode(0o755))
    }

    /// What is found as the edge, or nothing. It is there and says nothing.
    fn has_edge(&self, is_there: bool) -> std::io::Result<()> {
        let edge = self.installed.with_file_name("phux-edge");
        drop(std::fs::remove_file(&edge));
        if is_there {
            std::fs::write(&edge, "#!/bin/sh\nexec sleep 100\n")?;
            std::fs::set_permissions(&edge, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    }

    /// `how` has a line for each step that something happens at.
    fn stops(&self, how: &str) -> std::io::Result<()> {
        std::fs::write(self.server.beside("sock.stops"), how)
    }

    fn upgrade(&self) {
        let said = phux(&self.server, &["upgrade", "--json"]);
        assert_eq!(said.code, Some(0), "{said:?}");
    }

    /// Which program this process is now.
    fn is_the_new_one(&self) -> bool {
        let exe = std::fs::read_link(format!("/proc/{}/exe", self.server.pid()));
        exe.is_ok_and(|exe| exe.ends_with("phux-test-server"))
    }

    fn stores(&self, starts: &str) -> usize {
        let dir = self.server.dir();
        let all = [dir.clone(), dir.join("backups/v2.sqlite3")];
        let files = all.iter().filter_map(|dir| std::fs::read_dir(dir).ok());
        let names = files
            .flatten()
            .flatten()
            .map(|file| file.file_name().into_string());
        let is = |name: &String| name.starts_with(starts) && is_store(Path::new(name));
        names.flatten().filter(is).count()
    }
}

fn is_store(path: &Path) -> bool {
    path.extension().is_some_and(|end| end == "sqlite3")
}

/// Ten times under load: seven that end at one of the steps, where the old program
/// goes on each time, then one that comes through, and the rest from there.
#[cfg(target_os = "linux")]
#[test]
fn nothing_is_lost_wherever_it_stops() -> Tested {
    let keeps = "[defaults]\nshell = \"/bin/sh\"\nhistory-bytes = 67108864\n";
    let Some(site) = Site::new(keeps)? else {
        return Ok(());
    };
    let server = &site.server;
    let dir = tempfile::tempdir()?;
    let sh = |name: &str, text: String| with(server, name, &["bash", "-c", &text]);
    let counting = sh("counts", counts(dir.path()));
    let listening = sh("listens", listens(dir.path()));
    sh("asks", asks(dir.path()));
    site.update(true)?;
    let steps = std::cell::RefCell::new(STEPS.iter());
    let types = |text: &str| {
        let args = if text.contains('\n') {
            vec!["paste", "--submit", &listening, text]
        } else {
            vec!["send-keys", &listening, text, "Space", "Enter"]
        };
        phux(server, &args).code == Some(0)
    };
    let upgrade = || {
        let step = steps.borrow_mut().next();
        let how = step.map_or_else(String::new, |step| format!("{step} fails"));
        site.has_edge(step == Some(&"edge")).unwrap();
        site.stops(&how).unwrap();
        site.upgrade();
        until("one of them answers", || {
            (phux(server, &["ls"]).code == Some(0)).then_some(())
        });
        assert_eq!(site.is_the_new_one(), step.is_none(), "{how}");
    };
    let crossing = Crossing {
        upgrade: &upgrade,
        rows: &|| phux(server, &["snapshot", &counting, "--scrollback"]).out,
        types: &types,
    };
    nothing_is_lost(&crossing, dir.path());
    // Each that came to the store itself kept one: the first and the last three.
    assert_eq!(site.stores("before-phuxd-"), 4);
    assert_eq!(site.stores("v2-"), 0);
    Ok(())
}

/// Nothing waits for ever there.
#[cfg(target_os = "linux")]
#[test]
fn one_that_hangs_gives_everything_back() -> Tested {
    for (how, secs) in [("opened fails", 0), ("opened hangs", 10)] {
        let Some(mut site) = Site::new("")? else {
            return Ok(());
        };
        let at = with(&site.server, "work", &["cat"]);
        site.update(true)?;
        site.stops(how)?;
        let began = Instant::now();
        site.upgrade();
        until_within(Duration::from_secs(60), "the old one answers", || {
            (phux(&site.server, &["ls"]).code == Some(0)).then_some(())
        });
        let is_slow = began.elapsed() > Duration::from_secs(secs);
        assert!(is_slow && !site.is_the_new_one(), "{how}");
        phux(&site.server, &["send-keys", &at, "still here", "Enter"]).ok();
        shows(&site.server, &at, "still here");
        // It hears signals as before.
        assert!(site.server.end().success(), "{how}");
    }
    Ok(())
}

/// An old program with much history needs a while to say that it can have all
/// again. Nobody gives up what goes well meanwhile, nor the way back.
#[cfg(target_os = "linux")]
#[test]
fn an_old_program_that_is_slow_is_waited_for() -> Tested {
    // How long it takes, what happens, and whether the new one serves then.
    for (secs, how, is_new) in [(25, "", true), (25, "tried fails", false), (100, "", true)] {
        let Some(site) = Site::new("")? else {
            return Ok(());
        };
        let at = with(&site.server, "work", &["cat"]);
        site.update(true)?;
        site.old_is_slow(secs)?;
        site.stops(how)?;
        // It may give up waiting before the server does.
        phux(&site.server, &["upgrade", "--json"]);
        until_within(Duration::from_secs(30), "one of them answers", || {
            (phux(&site.server, &["ls"]).code == Some(0)).then_some(())
        });
        assert_eq!(site.is_the_new_one(), is_new, "{secs} s, {how:?}");
        phux(&site.server, &["send-keys", &at, "still here", "Enter"]).ok();
        shows(&site.server, &at, "still here");
        assert_eq!(site.stores("v2-"), 0, "{secs} s, {how:?}");
    }
    Ok(())
}

/// With no old program to go back to it goes on beside the store, which the next
/// start has again.
#[cfg(target_os = "linux")]
#[test]
fn without_the_old_one_everything_runs_on_beside_its_store() -> Tested {
    // What happens, how long it takes at least, and how many copies of before there are.
    for (step, secs, kept) in [
        ("read fails", 0, 0),
        ("opened fails", 0, 1),
        ("lock closed\nopened fails", 0, 1),
        ("copied hangs", 20, 0),
        ("opened hangs\ncopy beside hangs", 40, 1),
        ("opened fails\ncopy beside fails\nnew beside fails", 0, 1),
    ] {
        let Some(mut site) = Site::new("")? else {
            return Ok(());
        };
        let at = with(&site.server, "work", &["cat"]);
        site.update(false)?;
        site.stops(step)?;
        let began = Instant::now();
        site.upgrade();
        phux(&site.server, &["send-keys", &at, "still here", "Enter"]).ok();
        shows(&site.server, &at, "still here");
        assert!(site.is_the_new_one());
        assert!(began.elapsed() >= Duration::from_secs(secs), "{step}");
        let is_elsewhere = step.contains("new beside");
        assert_eq!(site.stores("v2-"), usize::from(!is_elsewhere), "{step}");
        assert_eq!(site.stores("before-phuxd-"), kept, "{step}");
        let again = phux(&site.server, &["upgrade", "--json"]);
        assert_eq!(again.code, Some(2), "{again:?}");
        site.stops("")?;
        assert!(site.server.end().success());
        site.server = Server::run_by(
            std::mem::replace(&mut site.server.home, tempfile::tempdir()?),
            &site.installed,
        );
        let listed = phux(&site.server, &["ls"]);
        assert!(listed.out.contains("work"), "{step}: {listed:?}");
    }
    Ok(())
}

/// From there on a phuxd takes the place of another. The file of the one that ran
/// is gone by then, and no phux in Rust knows what it leaves.
#[cfg(target_os = "linux")]
#[test]
fn one_goes_back_to_the_one_that_ran_before() -> Tested {
    let Some(mut site) = Site::new("")? else {
        return Ok(());
    };
    let at = with(&site.server, "work", &["cat"]);
    site.update(true)?;
    site.upgrade();
    assert!(site.is_the_new_one());
    let beside = site.installed.with_file_name("phux-test-server");
    let puts = |program: &Path| {
        let next = beside.with_extension("new");
        std::fs::copy(program, &next)?;
        std::fs::rename(&next, &beside)
    };
    let is_old = || {
        let exe = std::fs::read_link(format!("/proc/{}/exe", site.server.pid()));
        exe.is_ok_and(|exe| exe.to_string_lossy().ends_with(" (deleted)"))
    };
    let types = |text: &str| {
        phux(&site.server, &["send-keys", &at, text, "Enter"]).ok();
        shows(&site.server, &at, text);
    };
    for step in STEPS.into_iter().filter(|step| *step != "edge") {
        puts(&site.new)?;
        site.stops(&format!("{step} fails once"))?;
        site.upgrade();
        types(step);
        assert!(is_old(), "{step}");
    }
    site.stops("")?;
    site.upgrade();
    types("the next one");
    assert!(!is_old());

    // One in Rust says no before anything happens, and how to have it anyway.
    puts(&site.installed)?;
    let said = phux(&site.server, &["upgrade"]);
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("phux server stop"), "{said:?}");
    types("still here");
    assert_eq!(site.stores("v2-"), 0);
    assert!(site.server.end().success());
    Ok(())
}

/// Who was invited comes in while the server goes on beside its store, whatever
/// closes there, and after the next start. The edge lies beside the server that
/// is judged.
#[cfg(target_os = "linux")]
#[test]
fn a_guest_stays_while_the_store_of_before_can_not_be_used() -> Tested {
    let Some(new) = std::env::var_os("PHUX_TEST_SERVER").map(PathBuf::from) else {
        return Ok(());
    };
    // What the session is called there: without the store nobody knows its name.
    for (step, called) in [("read fails", "went-on"), ("opened fails", "plan")] {
        let mut here = Computer::new()?;
        here.program = install(here.home.path())?;
        let mut host = Host::on(here)?;
        let pair = host.invites(&["plan", "--as", "Ana"]);
        let id = pair["enrollment_ticket_id"].as_str().ok_or("no id")?;
        let ana = Computer::new()?;
        ana.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
        let sees = |host: &Host, when: &str, session: &str| {
            let listed = until_within(Duration::from_secs(20), when, || {
                let listed = ana.phux(&["ls", "--remote", "box"]).ok()?;
                listed.out.contains(session).then_some(listed.out)
            });
            assert!(!listed.contains("secret"), "{step}, {when}: {listed}");
            assert_eq!(host.status(id).as_deref(), Some("active"), "{step}, {when}");
        };
        sees(&host, "before", "plan");

        let program = &host.here.program;
        std::fs::copy(
            new.with_file_name("phux-edge"),
            program.with_file_name("phux-edge"),
        )?;
        std::fs::copy(&new, program.with_file_name("phux-test-server"))?;
        let stops = host.here.socket().with_extension("sock.stops");
        std::fs::write(&stops, step)?;
        host.here.does(&["upgrade"])?;
        sees(&host, "beside the store", called);
        host.here.does(&["kill", "--yes", called])?;
        std::fs::remove_file(&stops)?;
        host.starts_again()?;
        sees(&host, "after the next start", "plan");
    }
    Ok(())
}

/// The same program as if it were of the next version, in the place of another.
#[cfg(target_os = "linux")]
fn puts_next_version(from: &Path, to: &Path) -> std::io::Result<()> {
    let (own, next) = (b"2.0.0", b"2.0.9");
    let mut bytes = std::fs::read(from)?;
    let mut at = 0;
    while let Some(found) = bytes[at..].windows(own.len()).position(|part| part == own) {
        at += found;
        bytes[at..at + next.len()].copy_from_slice(next);
    }
    assert!(at > 0, "{} says no version", from.display());
    let partial = to.with_extension("other");
    std::fs::write(&partial, bytes)?;
    std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755))?;
    install_over(&partial, to)
}

/// A program of an update, in the place of one that runs.
#[cfg(target_os = "linux")]
fn install_over(from: &Path, to: &Path) -> std::io::Result<()> {
    let partial = to.with_extension("next");
    std::fs::copy(from, &partial)?;
    std::fs::rename(partial, to)
}

/// The server that goes on again needs the edge of its own build, and the one of
/// the next lies in its place by then. So does one whose edge ends later on.
#[cfg(target_os = "linux")]
#[test]
fn who_goes_back_has_its_own_edge() -> Tested {
    let Some(new) = std::env::var_os("PHUX_TEST_SERVER").map(PathBuf::from) else {
        return Ok(());
    };
    let mut here = Computer::new()?;
    here.program = install(here.home.path())?;
    let beside = here.program.with_file_name("phux-test-server");
    let edge = here.program.with_file_name("phux-edge");
    std::fs::copy(&new, &beside)?;
    std::fs::copy(new.with_file_name("phux-edge"), &edge)?;
    let host = Host::on(here)?;
    let pair = host.invites(&["plan", "--as", "Ana"]);
    let ana = Computer::new()?;
    ana.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    let sees = |when: &str| {
        for way in ["quic", "web"] {
            until_within(Duration::from_secs(20), &format!("{when}, {way}"), || {
                let listed = ana.phux(&["ls", "--remote", way]).ok()?;
                listed.out.contains("plan").then_some(())
            });
        }
    };
    // The same computer twice more, each by one way alone.
    let config = ana.home.path().join(".config/phux/config.toml");
    let known = std::fs::read_to_string(&config)?;
    let at = known.find("[[remote]]").ok_or("no entry")?;
    let more: Vec<_> = known[at..]
        .lines()
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with("name ") && !line.starts_with("endpoint "))
        .collect();
    let more = more.join("\n");
    dials(&config, "quic", &format!("quic://{}", host.quic), &more)?;
    dials(&config, "web", &format!("wss://{}", host.web), &more)?;
    sees("before");
    let pid = host.server.id();
    let runs = || std::fs::read_link(format!("/proc/{pid}/exe"));
    for step in ["read fails once", "opened fails once"] {
        puts_next_version(&new, &beside)?;
        puts_next_version(&new.with_file_name("phux-edge"), &edge)?;
        std::fs::write(host.here.socket().with_extension("sock.stops"), step)?;
        host.here.does(&["upgrade"])?;
        sees(step);
        assert!(runs()?.to_string_lossy().ends_with(" (deleted)"), "{step}");
    }
    // One that really takes over has its own, and nothing of the others stays.
    install_over(&new, &beside)?;
    install_over(&new.with_file_name("phux-edge"), &edge)?;
    host.here.does(&["upgrade"])?;
    sees("the next one");
    assert!(runs()?.ends_with("phux-test-server"));
    let found = format!(
        "find '{}' -path '*/builds/*/phux-edge'",
        host.here.home.path().display()
    );
    let kept = std::process::Command::new("sh")
        .args(["-c", &found])
        .output()?;
    assert_eq!(String::from_utf8(kept.stdout)?.lines().count(), 1);
    Ok(())
}

/// A cold start that is killed anywhere leaves a store that both programs open, as
/// often as somebody goes there and back.
#[test]
fn a_start_cut_off_anywhere_leaves_a_store_for_both() -> Tested {
    let Some(mut site) = Site::new("")? else {
        return Ok(());
    };
    for name in ["work", "play"] {
        with(&site.server, name, &["cat"]);
    }
    site.update(true)?;
    let old = site.installed.with_file_name(".phux-update-backup/phux");
    let blocks = |site: &Site| {
        let listed = phux(&site.server, &["ls", "--json"]).out;
        let ids = listed.lines().filter(|line| line.contains("\"id\""));
        let mut ids: Vec<String> = ids.map(str::to_owned).collect();
        ids.sort();
        ids
    };
    let before = blocks(&site);
    assert!(before.len() >= 2, "{before:?}");
    for step in ["copied", "tried", "store"] {
        assert!(site.server.end().success());
        site.stops(&format!("{step} dies"))?;
        let died = program_at(site.installed.as_os_str(), site.server.home.path()).status()?;
        assert!(!died.success(), "{step}: {died}");
        site.stops("")?;
        let mut is_first = true;
        for program in [&site.installed, &old] {
            if !std::mem::take(&mut is_first) {
                assert!(site.server.end().success());
            }
            let home = std::mem::replace(&mut site.server.home, tempfile::tempdir()?);
            site.server = Server::run_by(home, program);
            assert_eq!(blocks(&site), before, "{step}, {}", program.display());
        }
        assert_eq!(site.stores(".trying-"), 0, "{step}");
    }
    assert_eq!(
        site.stores("before-phuxd-"),
        4,
        "the first and the last three"
    );
    Ok(())
}

/// The number of a lock that is not open is none: nothing ends for it.
#[cfg(target_os = "linux")]
#[test]
fn a_lock_that_was_closed_is_in_nobodys_way() -> Tested {
    let Some(site) = Site::new("")? else {
        return Ok(());
    };
    let at = with(&site.server, "work", &["cat"]);
    site.update(true)?;
    for (how, is_new) in [("lock closed\nopened fails", false), ("lock closed", true)] {
        site.stops(how)?;
        site.upgrade();
        assert_eq!(site.is_the_new_one(), is_new, "{how:?}");
        phux(&site.server, &["send-keys", &at, how, "Enter"]).ok();
        shows(&site.server, &at, "closed");
    }
    Ok(())
}
