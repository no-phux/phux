//! The phux that somebody works with, and one that is in no release: it starts no
//! server in that one's place, and takes none over, whatever `TMPDIR` says.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::{Programs, Tested, copies, crosses, installs, is, makes, says, shows};
use crate::line::Computer;
use crate::server::until;

/// A folder that no system takes for one of its temporary ones.
const ELSEWHERE: &str = "/var/tmp";

/// What packaging writes a 1 behind, in a program that it hands out.
const MARK: &[u8] = b"phux is handed out by packaging:";

/// The same program as it is built, which nobody hands out.
fn in_no_release(program: &Path, folder: &Path) -> Tested<PathBuf> {
    let mut all = std::fs::read(program)?;
    let mark = all.windows(MARK.len()).position(|some| some == MARK);
    let at = mark.ok_or("it has no place for it")? + MARK.len();
    assert_eq!(all[at], b'1', "it is not handed out");
    all[at] = b'0';
    let own = folder.join("phux-in-no-release");
    std::fs::write(&own, all)?;
    // A Mac starts no program whose signature is not of its bytes.
    if cfg!(target_os = "macos") {
        let signed = Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(&own)
            .status()?;
        assert!(signed.success(), "{}", own.display());
    }
    Ok(own)
}

/// Somebody at their computer.
struct Person {
    here: Computer,
    env: Vec<(&'static str, String)>,
}

impl Person {
    fn command(&self, args: &[&str]) -> Command {
        let mut command = self.here.command(args);
        command.envs(self.env.iter().map(|(name, value)| (name, value)));
        command
    }

    fn starts(&self) -> Tested<Child> {
        let mut command = self.command(&["server", "--session", "work"]);
        let child = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        until("the server", || {
            let listed = self.command(&["ls"]).output().ok()?;
            listed.status.success().then_some(())
        });
        Ok(child)
    }

    /// Gives what it says to that.
    fn fails(&self, args: &[&str]) -> Tested<String> {
        let said = self.command(args).output()?;
        assert!(!said.status.success(), "{args:?}: {said:?}");
        Ok(String::from_utf8(said.stderr)?)
    }

    fn does(&self, args: &[&str]) -> Tested<String> {
        let said = self.command(args).output()?;
        assert!(said.status.success(), "{args:?}: {said:?}");
        Ok(String::from_utf8(said.stdout)?)
    }

    fn shows(&self, at: &str, text: &str) {
        until(text, || {
            let screen = self.does(&["snapshot", at]).ok()?;
            screen.contains(text).then_some(())
        });
    }
}

#[test]
fn a_server_that_somebody_uses_is_not_taken_over() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let folder = tempfile::tempdir()?;
    let own = in_no_release(&programs.blood, folder.path())?;
    let elsewhere = || tempfile::tempdir_in(ELSEWHERE);
    let below = || ("TMPDIR", ELSEWHERE.to_owned());
    // By its records, and by its socket alone.
    let records = programs.computer_at(elsewhere()?)?;
    let socket = elsewhere()?;
    let run = socket.path().to_str().ok_or("no text")?.to_owned();
    let at = format!("{run}/phux/phux2.sock");
    let people = [
        (records, vec![below()], "/state/phux"),
        (
            programs.computer()?,
            vec![
                below(),
                ("XDG_RUNTIME_DIR", run),
                ("PHUX_SOCKET", at.clone()),
            ],
            at.as_str(),
        ),
    ];
    for (here, env, root) in people {
        let person = Person { here, env };
        let mut server = person.starts()?;
        let made = person.does(&["new", "--json", "-s", "mine", "--", "/bin/cat"])?;
        let made: serde_json::Value = serde_json::from_str(&made)?;
        let pane = format!("@{}", made["terminal_id"]);
        person.does(&["send-keys", &pane, "before", "Enter"])?;

        installs(&person.here, &own)?;
        let why = person.fails(&["upgrade"])?;
        assert!(why.contains("into a local build"), "{why}");
        assert!(is(server.id(), &programs.rust)?);
        person.does(&["send-keys", &pane, "after", "Enter"])?;
        for word in ["before", "after"] {
            person.shows(&pane, word);
        }

        // Nor does it start there.
        person.does(&["server", "stop", "--yes"])?;
        server.wait()?;
        let why = person.fails(&["server"])?;
        for word in [root, "is the phux that you use"] {
            assert!(why.contains(word), "{word}: {why}");
        }
        installs(&person.here, &programs.rust)?;
        let mut server = person.starts()?;
        assert!(person.does(&["ls"])?.contains("mine"));
        person.does(&["server", "stop", "--yes"])?;
        server.wait()?;
    }
    Ok(())
}

/// A server in Blood asks the next one the same, before it holds anything back.
#[test]
fn nor_by_a_server_in_blood() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let own = in_no_release(&programs.blood, here.home.path())?;
    installs(&here, &own)?;
    let mut server = here.starts(&["--session", "work"])?;
    let pane = makes(&here, "mine", &["/bin/cat"])?;
    let real = here.home.path().join("real/phux");
    copies(&own, &real)?;
    let (real, between) = (real.display(), here.home.path().join("between"));
    // Only when it is asked what it is.
    let is_asked =
        format!("[ -z \"$PHUX_PROBE_BUILD_KIND\" ] || export XDG_STATE_HOME={ELSEWHERE}");
    std::fs::write(
        &between,
        format!("#!/bin/sh\n{is_asked}\nexec '{real}' \"$@\"\n"),
    )?;
    installs(&here, &between)?;
    let said = here.phux(&["upgrade"])?;
    assert_eq!(said.code, Some(2), "{said:?}");
    let why = format!("{ELSEWHERE}/phux is the phux that you use");
    assert!(said.err.contains(&why), "{said:?}");
    here.does(&["send-keys", &pane, "goes on", "Enter"])?;
    shows(&here, &pane, "goes on");
    assert!(says(&here, &["ls"])?.contains("mine"));
    here.stops()?;
    server.wait()?;
    Ok(())
}

/// Whoever goes on with a server also starts one from nothing on its store, and the
/// other way round, in a try as for somebody.
#[test]
fn who_takes_over_also_starts_there() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let mut server = here.starts(&["--session", "work"])?;
    makes(&here, "mine", &["/bin/cat"])?;
    crosses(&here, server.id(), &programs.blood)?;
    for next in [&programs.rust, &programs.blood] {
        here.stops()?;
        server.wait()?;
        server = here.starts(&[])?;
        assert!(says(&here, &["ls"])?.contains("mine"));
        crosses(&here, server.id(), next)?;
        assert!(says(&here, &["ls"])?.contains("mine"));
    }
    here.stops()?;
    server.wait()?;
    Ok(())
}
