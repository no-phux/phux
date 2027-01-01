//! Two servers of different builds on one computer, for the same person: each has
//! the program that reaches others inside, and keeps it in a folder. Neither takes
//! away what the other one needs, and what is left does not grow.

use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, SystemTime};

use crate::devices::dials;
use crate::forwards::{Runs, echoes, says_back};
use crate::guests::Tested;
use crate::line::Computer;
use crate::paired;
use crate::phone::doors;
use crate::server::until;

use super::waited_for::children;
use super::{Programs, copies, installs, is};

/// One of the two.
struct One {
    socket: PathBuf,
    program: PathBuf,
    /// What the computer calls it.
    name: &'static str,
    quic: String,
    web: String,
    child: Child,
}

impl One {
    fn start(here: &Computer, name: &'static str, program: &Path, socket: PathBuf) -> Tested<Self> {
        let (quic, web) = doors().ok_or("no free ports")?;
        let (quic, web) = (quic.to_string(), web.to_string());
        let program = program.to_owned();
        let child = Self::serves(here, &program, &socket, &quic, &web)?;
        Ok(Self {
            socket,
            program,
            name,
            quic,
            web,
            child,
        })
    }

    fn serves(
        here: &Computer,
        program: &Path,
        socket: &Path,
        quic: &str,
        web: &str,
    ) -> Tested<Child> {
        let mut command = command(here, program, socket, &["server", "--session", "work"]);
        command.args(["--quic", quic, "--listen", web]);
        let child = command.env("PHUX_WS_SECURE", "1").spawn()?;
        until("the server", || {
            let said = self::command(here, program, socket, &["ls"])
                .output()
                .ok()?;
            said.status.success().then_some(())
        });
        Ok(child)
    }

    fn does(&self, here: &Computer, args: &[&str]) -> Tested {
        let said = command(here, &self.program, &self.socket, args).output()?;
        assert!(said.status.success(), "{args:?}: {said:?}");
        Ok(())
    }

    fn starts_anew(&mut self, here: &Computer) -> Tested {
        self.does(here, &["server", "stop", "--yes"])?;
        self.child.wait()?;
        self.child = Self::serves(here, &self.program, &self.socket, &self.quic, &self.web)?;
        Ok(())
    }

    /// A forward over the network through this server, by its own program.
    fn forwards(&self, here: &Computer, echo: u16) -> (Runs, u16) {
        let to = format!("0:localhost:{echo}");
        until("a forward", || {
            let args = ["forward", "-L", &to, "--remote", self.name];
            let runs = command(here, &self.program, &self.socket, &args);
            let runs = Runs::new(runs);
            let port = runs.port_if_any()?;
            Some((runs, port))
        })
    }

    /// What reaches others for it ends, and it starts that again from its file.
    fn loses_its_edge(&self) {
        let edge = || {
            let all = children(self.child.id());
            all.into_iter()
                .find(|(_, _, args)| args.contains("phux-edge"))
                .map(|(pid, ..)| pid)
        };
        let had = until("its edge", edge);
        let had = rustix::process::Pid::from_raw(had).unwrap();
        rustix::process::kill_process(had, rustix::process::Signal::KILL).unwrap();
        until("another edge", || {
            edge().filter(|now| *now != had.as_raw_nonzero().get())
        });
    }
}

fn command(here: &Computer, program: &Path, socket: &Path, args: &[&str]) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    let set = here.command(&[]);
    let set = set
        .get_envs()
        .filter_map(|(name, value)| Some((name, value?)));
    command.env_clear().envs(set).env("PHUX_SOCKET", socket);
    command.current_dir(here.home.path()).args(args);
    command.stdin(Stdio::null());
    command
}

/// The folders in each folder of this name.
fn folders(at: &Path, name: &str) -> Vec<Vec<PathBuf>> {
    let Ok(all) = std::fs::read_dir(at) else {
        return Vec::new();
    };
    let all: Vec<_> = all.flatten().map(|one| one.path()).collect();
    let mut found = Vec::new();
    for one in all
        .into_iter()
        .filter(|one| one.is_dir() && !one.is_symlink())
    {
        if one.file_name().is_some_and(|is| is == name) {
            let inside = std::fs::read_dir(&one).into_iter().flatten().flatten();
            found.push(inside.map(|one| one.path()).collect());
        } else {
            found.extend(folders(&one, name));
        }
    }
    found
}

#[test]
fn neither_takes_what_the_other_one_needs() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let other = PathBuf::from(std::env::var_os("PHUX_TEST_OTHER").ok_or("no other build")?);
    let mut here = programs.computer()?;
    here.program = here.home.path().join("a/phux");
    copies(&programs.blood, &here.program)?;
    let home = here.home.path();
    let second = home.join("b/phux");
    copies(&other, &second)?;
    let config = home.join(".config/phux/config.toml");
    paired::write_paired_policy(&config);
    let enrolled = paired::enroll_client(home, |args, stdin| {
        paired::output_with_stdin(here.command(args), stdin)
    });
    let mut a = One::start(&here, "first", &here.program, here.socket())?;
    let mut b = One::start(&here, "second", &second, here.own())?;
    let pair = here.phux(&["pair", "--json"])?.json();
    let token = home.join("token");
    std::fs::write(&token, pair["token"].as_str().ok_or("no token")?)?;
    let more = format!(
        "token-file = \"{}\"\ncert-fingerprint = \"{}\"\n{}",
        token.display(),
        pair["cert_fingerprint"].as_str().ok_or("no fingerprint")?,
        enrolled.remote_lines()
    );
    for one in [&a, &b] {
        dials(&config, one.name, &format!("quic://{}", one.quic), &more)?;
    }

    let echo = echoes();
    let works = |port: u16, when: &str| {
        let said = says_back(port, b"over there").unwrap();
        assert_eq!(said, b"over there", "{when}");
    };
    let (first, through_a) = a.forwards(&here, echo);
    let (second_runs, through_b) = b.forwards(&here, echo);
    works(through_a, "before");
    works(through_b, "before");

    // The first one gets a third build, which is the one of the other.
    installs(&here, &other)?;
    a.does(&here, &["upgrade", "--json"])?;
    assert!(is(a.child.id(), &other)?);
    works(through_b, "after the upgrade of the other one");
    a.starts_anew(&here)?;
    works(through_b, "after another start of the other one");
    for one in [&a, &b] {
        one.loses_its_edge();
        let (_runs, port) = one.forwards(&here, echo);
        works(port, one.name);
    }
    // And the other way round.
    b.starts_anew(&here)?;
    a.loses_its_edge();
    let (runs, port) = a.forwards(&here, echo);
    works(port, "after another start of the second one");
    // One that runs would fetch a copy again by itself.
    drop((first, second_runs, runs));

    let kept = folders(home, "builds");
    assert_eq!(kept.len(), 2, "one for each server: {kept:?}");
    assert!(kept.iter().all(|all| all.len() == 1), "{kept:?}");

    the_commands_find_theirs(&here, &programs.blood)?;
    for one in [&mut a, &mut b] {
        one.does(&here, &["server", "stop", "--yes"])?;
        one.child.wait()?;
    }
    Ok(())
}

/// Commands have a folder of their own for it. What another build left there goes
/// once it is old, and who finds nothing makes it anew and says nothing of it.
fn the_commands_find_theirs(here: &Computer, old: &Path) -> Tested {
    let of_commands = || {
        let all = folders(here.home.path(), "edge").into_iter().flatten();
        all.filter(|one| one.is_dir()).collect::<Vec<_>>()
    };
    let looks = |program: &Path| -> Tested {
        let args = ["ls", "--remote", "first"];
        let said = command(here, program, &here.socket(), &args).output()?;
        assert!(said.status.success() && said.stderr.is_empty(), "{said:?}");
        Ok(())
    };
    let mut all = of_commands();
    assert_eq!(all.len(), 2, "{all:?}");
    let days_ago = SystemTime::now() - Duration::from_hours(72);
    // Whoever writes one takes the old ones away, and the next look writes its own.
    for program in [old, &here.program, old] {
        for one in &all {
            std::fs::File::open(one)?.set_modified(days_ago)?;
        }
        // The own one is gone too, as when somebody clears the folder.
        for one in &all {
            drop(std::fs::remove_file(one.join("phux-edge")));
            std::fs::File::open(one)?.set_modified(days_ago)?;
        }
        looks(program)?;
        looks(program)?;
        all = of_commands();
        assert_eq!(all.len(), 1, "{all:?}");
    }
    Ok(())
}
