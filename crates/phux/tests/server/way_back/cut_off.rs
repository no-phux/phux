//! The way from the released phux to Blood, and back, when something comes between:
//! the process is killed, there is no room to write, or the other one never answers.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Child;

use crate::guests::Tested;
use crate::line::Computer;
use crate::server::until;

use super::{Programs, crosses, installs, is, makes, puts_between, says, shows};

/// How far an upgrade is when the process is killed. What is missed, as it was too
/// quick for who looks, is killed once it is over.
#[derive(Clone, Copy, Debug)]
enum Moment {
    Asked,
    /// What runs is written down.
    Written,
    /// And read by the next program, which may have begun.
    Read,
    /// The next program is there, and may be taking over.
    Begun,
    Answered,
}

const MOMENTS: [Moment; 5] = [
    Moment::Asked,
    Moment::Written,
    Moment::Read,
    Moment::Begun,
    Moment::Answered,
];

impl Moment {
    fn wait(self, here: &Computer, server: u32, next: &Path, asks: &mut Child) {
        let left = here.socket().with_extension("sock.upgrade");
        let mut was_there = false;
        until(&format!("{self:?}"), || {
            let is_there = left.exists();
            was_there |= is_there;
            let has_come = match self {
                Self::Asked => true,
                Self::Written => is_there,
                Self::Read => was_there && !is_there,
                Self::Begun => is(server, next).unwrap_or_default(),
                Self::Answered => false,
            };
            (has_come || asks.try_wait().unwrap().is_some()).then_some(())
        });
    }
}

/// The programs end with the process, as with any crash. What was written down is
/// there for either of the two.
#[test]
fn killed_anywhere_it_keeps_what_was_written_down() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let mut server = here.starts(&["--session", "work"])?;
    here.does(&[
        "mail", "send", "bob", "-m", "hello", "--as", "ann", "-t", "t",
    ])?;
    let mut made = Vec::new();
    for (n, moment) in MOMENTS.into_iter().cycle().take(15).enumerate() {
        for (way, next) in [&programs.blood, &programs.rust].into_iter().enumerate() {
            let name = format!("made-{n}-{way}");
            makes(&here, &name, &["/bin/cat"])?;
            made.push(name);
            installs(&here, next)?;
            let mut asks = here.command(&["upgrade"]).spawn()?;
            moment.wait(&here, server.id(), next, &mut asks);
            server.kill()?;
            server.wait()?;
            asks.wait()?;
            server = here.starts(&[])?;
            let listed = until("it answers", || says(&here, &["ls"]).ok());
            for name in &made {
                assert!(listed.contains(name), "{moment:?}, {name}: {listed}");
            }
            assert!(is(server.id(), next)?);
        }
    }
    let mail = says(&here, &["mail", "read", "--peek", "--as", "bob"])?;
    assert_eq!(mail.matches("hello").count(), 1, "{mail}");
    ends(&here, server)
}

fn ends(here: &Computer, mut server: Child) -> Tested {
    here.stops()?;
    server.wait()?;
    Ok(())
}

/// Each folder of the store, which nobody can write into meanwhile.
struct Shut(Vec<PathBuf>);

impl Shut {
    fn new(at: &Path) -> Self {
        let mut all = Vec::new();
        folders(at, &mut all);
        let shut = Self(all);
        shut.may_write(false);
        shut
    }

    fn may_write(&self, may: bool) {
        for one in &self.0 {
            let mode = std::fs::Permissions::from_mode(if may { 0o700 } else { 0o500 });
            drop(std::fs::set_permissions(one, mode));
        }
    }
}

impl Drop for Shut {
    fn drop(&mut self) {
        self.may_write(true);
    }
}

fn folders(at: &Path, all: &mut Vec<PathBuf>) {
    all.push(at.to_owned());
    for one in std::fs::read_dir(at).into_iter().flatten().flatten() {
        if one.file_type().is_ok_and(|is| is.is_dir()) {
            folders(&one.path(), all);
        }
    }
}

/// A chat outlives a server that is killed. The one that is started then did not
/// begin it, and hands it on all the same.
#[test]
fn a_chat_goes_along_after_a_crash() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let mut server = here.starts(&["--session", "work"])?;
    here.does(&["chat", "new", "talk", "--json"])?;
    let mut all = Vec::new();
    for (n, next) in [&programs.blood, &programs.blood, &programs.rust]
        .into_iter()
        .enumerate()
    {
        server.kill()?;
        server.wait()?;
        server = here.starts(&[])?;
        for when in ["before", "after"] {
            if when == "after" {
                installs(&here, next)?;
                crosses(&here, server.id(), next)?;
            }
            let line = format!("{when} {n}");
            here.does(&["chat", "send", "talk", "-m", &line])?;
            all.push(line);
        }
    }
    let read = says(&here, &["chat", "read", "talk", "--json"])?;
    let read: serde_json::Value = serde_json::from_str(&read)?;
    let lines = read["lines"].as_array().ok_or("no lines")?;
    let lines: Vec<_> = lines.iter().map(|line| line["said"].as_str()).collect();
    assert_eq!(lines, all.iter().map(|it| Some(&**it)).collect::<Vec<_>>());
    ends(&here, server)
}

/// Whatever becomes of the upgrade, all that runs goes on.
#[test]
fn without_room_to_write_everything_runs_on() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let server = here.starts(&["--session", "work"])?;
    let at = makes(&here, "runs", &["/bin/cat"])?;
    let types = |text: &str| -> Tested {
        here.does(&["send-keys", &at, text, "Enter"])?;
        shows(&here, &at, text);
        Ok(())
    };
    types("before")?;
    for (next, name) in [(&programs.blood, "Blood"), (&programs.rust, "Rust")] {
        installs(&here, next)?;
        let shut = Shut::new(&here.home.path().join("state"));
        let said = here.phux(&["upgrade"])?;
        types(&format!("no room for {name}"))?;
        drop(shut);
        assert!(said.code == Some(0) || !said.err.is_empty(), "{said:?}");
        crosses(&here, server.id(), next)?;
        types(&format!("room for {name}"))?;
    }
    shows(&here, &at, "before");
    ends(&here, server)
}

/// It is asked before anything ends, and not waited for without end. The released
/// one does the same with Blood, and takes 100 s for it.
#[test]
fn one_that_never_answers_is_not_waited_for() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let server = here.starts(&["--session", "work"])?;
    let at = makes(&here, "runs", &["/bin/cat"])?;
    crosses(&here, server.id(), &programs.blood)?;
    puts_between(&here, &programs.rust, "exec sleep 300")?;
    let said = here.phux(&["upgrade"])?;
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("did not answer"), "{said:?}");
    assert!(is(server.id(), &programs.blood)?);
    here.does(&["send-keys", &at, "still here", "Enter"])?;
    shows(&here, &at, "still here");
    crosses(&here, server.id(), &programs.rust)?;
    shows(&here, &at, "still here");
    ends(&here, server)
}
