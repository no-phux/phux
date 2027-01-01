//! Another program takes the place of this server while everything runs, the one
//! that `just server-judge` judges. Whatever stops it there, all goes on.
//!
//! It stops at a step that a file beside the socket names, in a development build
//! alone (`blood/server/takeover.blood`).

use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::cli::{phux, shows, with};
use crate::crossing::{Crossing, asks, counts, listens, nothing_is_lost};
use crate::person::configure;
use crate::server::{Server, until};

type Tested = Result<(), Box<dyn Error>>;

/// Each step until the store itself is open.
const STEPS: [&str; 6] = ["read", "built", "copied", "tried", "store", "opened"];

/// The server of this repository in Rust, and where it is installed.
struct Site {
    server: Server,
    installed: PathBuf,
    new: PathBuf,
}

impl Site {
    /// `None` when no other server is judged.
    fn new(config: &str) -> Result<Option<Self>, Box<dyn Error>> {
        let Some(new) = std::env::var_os("PHUX_TEST_SERVER").map(PathBuf::from) else {
            return Ok(None);
        };
        let home = tempfile::tempdir()?;
        configure(home.path(), config)?;
        // In a folder of this name a program is a development build.
        let installed = home.path().join("target/phux");
        std::fs::create_dir(home.path().join("target"))?;
        let built = ["CARGO", "NEXTEST"].map(|by| format!("{by}_BIN_EXE_phux"));
        let built = built.iter().find_map(std::env::var_os).ok_or("no phux")?;
        std::fs::copy(built, &installed)?;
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

/// Ten times under load: six that end at one of the steps, where the old program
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
    assert_eq!(site.stores("before-phuxd-"), 1, "the store of the old one");
    assert_eq!(site.stores("v2-"), 0);
    Ok(())
}

/// Nothing waits for ever there.
#[cfg(target_os = "linux")]
#[test]
fn one_that_hangs_gives_everything_back() -> Tested {
    let Some(site) = Site::new("")? else {
        return Ok(());
    };
    let at = with(&site.server, "work", &["cat"]);
    site.update(true)?;
    site.stops("opened hangs")?;
    let began = Instant::now();
    site.upgrade();
    crate::server::until_within(Duration::from_secs(60), "the old one answers", || {
        (phux(&site.server, &["ls"]).code == Some(0)).then_some(())
    });
    assert!(began.elapsed() > Duration::from_secs(10) && !site.is_the_new_one());
    phux(&site.server, &["send-keys", &at, "still here", "Enter"]).ok();
    shows(&site.server, &at, "still here");
    Ok(())
}

/// With no old program to go back to it goes on beside the store, which the next
/// start has again.
#[cfg(target_os = "linux")]
#[test]
fn without_the_old_one_everything_runs_on_beside_its_store() -> Tested {
    for step in ["read", "opened"] {
        let Some(mut site) = Site::new("")? else {
            return Ok(());
        };
        let at = with(&site.server, "work", &["cat"]);
        site.update(false)?;
        site.stops(&format!("{step} fails"))?;
        site.upgrade();
        phux(&site.server, &["send-keys", &at, "still here", "Enter"]).ok();
        shows(&site.server, &at, "still here");
        assert!(site.is_the_new_one());
        assert_eq!(site.stores("v2-"), 1, "{step}");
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
