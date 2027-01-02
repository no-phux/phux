//! From the phux that people have, which is the server in Rust, to the one file in
//! Blood and back to it, as `phux update` and its `--rollback` put them in their
//! place: what runs goes on, and what was made on either side is there on the other.
//!
//! `just server-judge` names both programs. Without them there is nothing to do.

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;

use crate::cli::Said;
use crate::crossing::{Crossing, asks, counts, listens, nothing_is_lost};
use crate::guests::{Host, Tested};
use crate::line::Computer;
use crate::server::{until, until_within};

mod asked_before;
mod crashed;
mod cut_off;
mod forwarded;
mod kept_away;
mod memory;
mod missions;
mod pages;
mod side_by_side;
mod stays_old;
mod waited_for;

/// The released phux, and phux in Blood as a release hands it out.
pub struct Programs {
    pub rust: PathBuf,
    pub blood: PathBuf,
}

impl Programs {
    pub fn new() -> Option<Self> {
        let named = |key| std::env::var_os(key).map(PathBuf::from);
        let both = Self {
            rust: named("PHUX_TEST_RELEASED")?,
            blood: named("PHUX_TEST_ONE")?,
        };
        // Started where they lie, they don't say so to the judge themselves.
        crate::runner::note("phux");
        Some(both)
    }

    /// Somebody who has the released one.
    pub fn computer(&self) -> Tested<Computer> {
        self.computer_at(tempfile::tempdir()?)
    }

    fn computer_at(&self, home: tempfile::TempDir) -> Tested<Computer> {
        let mut here = Computer::at(home, PathBuf::new())?;
        here.profile = Some("default");
        here.program = here.home.path().join(".local/bin/phux");
        installs(&here, &self.rust)?;
        Ok(here)
    }
}

pub fn copies(from: &Path, to: &Path) -> Tested {
    std::fs::create_dir_all(to.parent().ok_or("no folder")?)?;
    let next = to.with_extension("next");
    // Not by this process: a program that it starts meanwhile would have the file
    // open to write, and then nobody can run it.
    let copied = std::process::Command::new("cp")
        .args([from, &next])
        .status()?;
    assert!(copied.success(), "{}", from.display());
    std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(next, to)?;
    Ok(())
}

/// As `phux update` does, which keeps the one of before.
pub fn installs(here: &Computer, program: &Path) -> Tested {
    if here.program.exists() {
        let kept = here.program.with_file_name(".phux-update-backup/phux");
        copies(&here.program, &kept)?;
    }
    copies(program, &here.program)
}

/// Whether the process is this program, whatever lies in its place by now.
#[cfg(target_os = "macos")]
pub fn is(pid: u32, program: &Path) -> Tested<bool> {
    let args = ["-a", "-p", &pid.to_string(), "-d", "txt", "-F", "s"];
    let said = std::process::Command::new("lsof").args(args).output()?;
    let said = String::from_utf8(said.stdout)?;
    // The program itself is the first file, and its libraries follow.
    let size = said.lines().find_map(|line| line.strip_prefix('s'));
    Ok(size.ok_or("no program")?.parse::<u64>()? == std::fs::metadata(program)?.size())
}

/// Whether the process is this program, whatever lies in its place by now.
#[cfg(not(target_os = "macos"))]
pub fn is(pid: u32, program: &Path) -> Tested<bool> {
    let runs = std::fs::metadata(format!("/proc/{pid}/exe"))?;
    Ok(runs.size() == std::fs::metadata(program)?.size())
}

fn crosses(here: &Computer, pid: u32, program: &Path) -> Tested {
    installs(here, program)?;
    here.does(&["upgrade", "--json"])?;
    assert!(is(pid, program)?, "another program serves");
    Ok(())
}

/// The pane shows it, in the end.
fn shows(here: &Computer, at: &str, text: &str) {
    until(text, || {
        let said = here.phux(&["snapshot", at, "--scrollback"]).ok()?;
        said.out.contains(text).then_some(())
    });
}

fn makes(here: &Computer, name: &str, program: &[&str]) -> Tested<String> {
    let args = [&["new", "--json", "-s", name, "--"], program].concat();
    let made = here.phux(&args)?.json();
    Ok(format!("@{}", made["terminal_id"]))
}

fn says(here: &Computer, args: &[&str]) -> Tested<String> {
    let said = here.phux(args)?;
    assert_eq!(said.code, Some(0), "{args:?}: {said:?}");
    Ok(said.out)
}

/// An editor, as far as phux can see: a screen of its own, with colours, and each
/// line that is typed.
const EDITS: &str = r"printf '\033[?1049h\033[2J\033[5;7H\033[1;31mtitle\033[0m\033[10;1H'
while read -r line; do printf '<%s>\r\n' \x22$line\x22; done";

/// What a person has there, and what they make on the way.
struct Work {
    host: Host,
    shell: String,
    editor: String,
    asker: String,
    /// Where the shared folder is.
    _place: tempfile::TempDir,
    /// What was done so far, one word for each time.
    so_far: Vec<&'static str>,
}

impl Work {
    fn new(here: Computer) -> Tested<Self> {
        let host = Host::on(here)?;
        let here = &host.here;
        let shell = makes(here, "shell", &["/bin/sh"])?;
        here.does(&["send-keys", &shell, "x=kept; cd /usr", "Enter"])?;
        let edits = EDITS.replace("\\x22", "\"");
        let editor = makes(here, "editor", &["/bin/sh", "-c", &edits])?;
        shows(here, &editor, "title");
        let asker = makes(here, "asker", &["/bin/cat"])?;
        here.does(&["chat", "new", "talk", "--json"])?;
        here.does(&["tag", "add", &editor, "mine"])?;
        here.does(&["rename", &editor, "the editor"])?;
        here.does(&["claim", "take", "/work", "--as", "ann", "--ttl", "5h"])?;
        let place = crate::share::place()?;
        let folder = place.path().join("files");
        std::fs::create_dir(&folder)?;
        std::fs::write(folder.join("one"), "first\n")?;
        let folder = folder.to_str().ok_or("no text")?;
        here.does(&["share", "create", folder, "--name", "files"])?;
        Ok(Self {
            shell,
            editor,
            asker,
            _place: place,
            so_far: Vec::new(),
            host,
        })
    }

    /// Something of each kind, by whichever program serves now.
    fn goes_on(&mut self, when: &'static str) -> Tested {
        let here = &self.host.here;
        let text = format!("echo $x-{when} $PWD");
        here.does(&["send-keys", &self.shell, &text, "Enter"])?;
        here.does(&["send-keys", &self.editor, when, "Enter"])?;
        here.does(&["chat", "send", "talk", "-m", when])?;
        here.does(&[
            "mail", "send", "bob", "-m", when, "--as", "ann", "-t", "work",
        ])?;
        // What the other one was asked is answered here.
        if let Some(before) = self.so_far.last() {
            let text = format!("yes {before}");
            let args = ["agent", "answer", "--allow-unlisted", "--id", before];
            here.does(&[&args[..], &["--text", &text, &self.asker]].concat())?;
        }
        here.does(&["ask", "--id", when, &self.asker, &format!("{when}?")])?;
        makes(here, &format!("made-{when}"), &["/bin/cat"])?;
        self.so_far.push(when);
        self.is_all_there()
    }

    fn is_all_there(&self) -> Tested {
        let here = &self.host.here;
        for when in &self.so_far {
            shows(here, &self.shell, &format!("kept-{when} /usr"));
            shows(here, &self.editor, &format!("<{when}>"));
            shows(here, &self.editor, "title");
            self.is_answered(when)?;
        }
        let read = says(here, &["chat", "read", "talk", "--json"])?;
        let read: Value = serde_json::from_str(&read)?;
        let lines = read["lines"].as_array().ok_or("no lines")?;
        let said: Vec<_> = lines
            .iter()
            .filter_map(|line| line["said"].as_str())
            .collect();
        assert_eq!(said, self.so_far);
        let mail = says(here, &["mail", "read", "--peek", "--as", "bob"])?;
        let listed = says(here, &["ls"])?;
        for when in &self.so_far {
            assert_eq!(mail.matches(when).count(), 1, "{when}: {mail}");
            assert!(listed.contains(&format!("made-{when}")), "{listed}");
        }
        assert!(says(here, &["ls", "--json"])?.contains("the editor"));
        assert!(says(here, &["tag", "ls", &self.editor])?.contains("mine"));
        assert!(says(here, &["claim", "list"])?.contains("/work"));
        assert_eq!(says(here, &["share", "read", "files", "one"])?, "first\n");
        Ok(())
    }

    /// The last question is open, and each before it has the answer that it got.
    fn is_answered(&self, when: &str) -> Tested {
        let here = &self.host.here;
        if self.so_far.last() == Some(&when) {
            let open = says(here, &["agent", "questions", &self.asker])?;
            assert!(open.contains(&format!("{when}?")), "{open}");
            return Ok(());
        }
        let said = says(here, &["ask", "--result", when, &self.asker])?;
        assert_eq!(said.trim(), format!("yes {when}"));
        Ok(())
    }
}

/// An invited person who looks from another computer.
fn joins(host: &Host, name: &str) -> Tested<(Computer, String)> {
    let pair = host.invites(&["plan", "--as", name]);
    let id = pair["enrollment_ticket_id"].as_str().ok_or("no id")?;
    let person = Computer::new()?;
    person.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    Ok((person, id.to_owned()))
}

fn sees(person: &Computer, when: &str) {
    until_within(Duration::from_secs(20), when, || {
        let listed = person.phux(&["ls", "--remote", "box"]).ok()?;
        assert!(!listed.out.contains("secret"), "{listed:?}");
        listed.out.contains("plan").then_some(())
    });
}

#[test]
fn what_a_person_has_goes_there_and_back() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let mut work = Work::new(programs.computer()?)?;
    let pid = work.host.server.id();
    let (ann, ann_is) = joins(&work.host, "Ann")?;
    work.goes_on("first")?;
    sees(&ann, "before");

    crosses(&work.host.here, pid, &programs.blood)?;
    work.is_all_there()?;
    sees(&ann, "in Blood");
    let (bea, bea_is) = joins(&work.host, "Bea")?;
    sees(&bea, "in Blood");
    work.goes_on("second")?;

    crosses(&work.host.here, pid, &programs.rust)?;
    work.is_all_there()?;
    for (one, id) in [(&ann, &ann_is), (&bea, &bea_is)] {
        sees(one, "in Rust again");
        assert_eq!(work.host.status(id).as_deref(), Some("active"));
    }
    work.goes_on("third")?;

    crosses(&work.host.here, pid, &programs.blood)?;
    work.goes_on("fourth")?;
    // And when nothing runs any more, each has the records of the other.
    installs(&work.host.here, &programs.rust)?;
    work.host.starts_again()?;
    let listed = says(&work.host.here, &["ls"])?;
    for when in &work.so_far {
        assert!(listed.contains(&format!("made-{when}")), "{listed}");
    }
    sees(&bea, "after another start");
    Ok(())
}

/// An agent asks and waits for it, and the answer comes from the other server.
#[test]
fn who_waits_for_an_answer_gets_it_after_the_way() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let mut server = here.starts(&["--session", "work"])?;
    let asker = makes(&here, "asker", &["/bin/cat"])?;
    for (n, next) in [&programs.blood, &programs.rust].into_iter().enumerate() {
        let id = format!("q{n}");
        let mut asks = here.command(&["ask", "--wait", "--id", &id, &asker, "Go on?"]);
        let asks = asks.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        until("the question", || {
            let open = here.phux(&["agent", "questions", &asker]).ok()?;
            open.out.contains("Go on?").then_some(())
        });
        crosses(&here, server.id(), next)?;
        let answer = ["agent", "answer", "--allow-unlisted", "--id", &id];
        here.does(&[&answer[..], &["--text", "go", &asker]].concat())?;
        let said = Said::of(asks.wait_with_output()?);
        assert_eq!((said.code, said.out.trim()), (Some(0), "go"), "{said:?}");
    }
    here.stops()?;
    server.wait()?;
    Ok(())
}

/// Ten times across, five each way, while programs write, ask and are typed to.
#[test]
fn nothing_is_lost_or_there_twice_between_the_two() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let config = here.home.path().join(".config/phux/config.toml");
    let keeps = "[defaults]\nshell = \"/bin/sh\"\nhistory-bytes = 67108864\n";
    std::fs::write(config, keeps)?;
    let mut server = here.starts(&["--session", "work"])?;
    let dir = tempfile::tempdir()?;
    let bash = |name: &str, text: String| makes(&here, name, &["bash", "-c", &text]);
    let counting = bash("counts", counts(dir.path()))?;
    let listening = bash("listens", listens(dir.path()))?;
    bash("asks", asks(dir.path()))?;
    let to_blood = std::cell::Cell::new(true);
    let upgrade = || {
        let is_there = to_blood.replace(!to_blood.get());
        let next = if is_there {
            &programs.blood
        } else {
            &programs.rust
        };
        crosses(&here, server.id(), next).unwrap();
    };
    let types = |text: &str| {
        let args = if text.contains('\n') {
            vec!["paste", "--submit", &listening, text]
        } else {
            vec!["send-keys", &listening, text, "Space", "Enter"]
        };
        here.phux(&args).is_ok_and(|said| said.code == Some(0))
    };
    let rows = || {
        here.phux(&["snapshot", &counting, "--scrollback"])
            .unwrap()
            .out
    };
    let crossing = Crossing {
        upgrade: &upgrade,
        rows: &rows,
        types: &types,
    };
    nothing_is_lost(&crossing, dir.path());
    here.stops()?;
    server.wait()?;
    Ok(())
}

/// A program in a place where another one changes what it reads or says.
fn puts_between(here: &Computer, program: &Path, script: &str) -> Tested {
    let real = here.home.path().join("real/phux");
    copies(program, &real)?;
    let real = real.display();
    let text = format!(
        "#!/bin/bash\nif [ -n \"$PHUX_PROBE_UPGRADE_BLOB\" ]; then real='{real}'; cat >left; {script}; fi\nexec '{real}' \"$@\"\n"
    );
    let between = here.home.path().join("between");
    std::fs::write(&between, text)?;
    installs(here, &between)
}

/// It reads all of it before anything ends, and says what stands in the way.
#[test]
fn what_the_released_one_can_not_read_is_refused_and_everything_runs_on() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let mut server = here.starts(&["--session", "work"])?;
    let at = makes(&here, "runs", &["/bin/cat"])?;
    crosses(&here, server.id(), &programs.blood)?;
    let changes = |from: &str, to: &str| {
        format!(
            "LC_ALL=C perl -pi -e 's/\"{from}\"/\"{to}\"/' left; \"$real\" --version <left; exit"
        )
    };
    let lacks = |word: &str| format!("\"$real\" --version <left | grep -v {word}; exit");
    for (script, why) in [
        (changes("host", "hots"), "unknown field `hots`"),
        (changes("listener", "hearer"), "missing field `listener`"),
        (lacks("upgrade-store-lock-taken-over"), "too old"),
        (
            lacks("upgrade-blob-readable"),
            "does not say that it can take over",
        ),
    ] {
        puts_between(&here, &programs.rust, &script)?;
        let said: Said = here.phux(&["upgrade"])?;
        assert_eq!(said.code, Some(2), "{said:?}");
        assert!(said.err.contains(why), "{why}: {said:?}");
        assert!(is(server.id(), &programs.blood)?);
        here.does(&["send-keys", &at, why, "Enter"])?;
        shows(&here, &at, why);
    }
    crosses(&here, server.id(), &programs.rust)?;
    shows(&here, &at, "too old");
    here.stops()?;
    server.wait()?;
    Ok(())
}

/// A released phux before that word would take the server for one of 1.x there, and
/// end all that runs.
#[test]
fn a_server_at_another_name_has_the_same_way_back() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let at = here.own();
    let run =
        |args: &[&str]| -> Tested<Said> { Ok(Said::of(here.command_at(&at, args).output()?)) };
    let mut server = here
        .command_at(&at, &["server", "--session", "work"])
        .spawn()?;
    until("the server", || {
        (run(&["ls"]).ok()?.code == Some(0)).then_some(())
    });
    let made = run(&["new", "--json", "-s", "runs", "--", "/bin/cat"])?.json();
    let pane = format!("@{}", made["terminal_id"]);
    let types = |text: &str| -> Tested {
        run(&["send-keys", &pane, text, "Enter"])?.ok();
        until(text, || {
            run(&["snapshot", &pane])
                .ok()?
                .out
                .contains(text)
                .then_some(())
        });
        Ok(())
    };
    types("before")?;
    installs(&here, &programs.blood)?;
    run(&["upgrade"])?.ok();
    assert!(is(server.id(), &programs.blood)?);
    types("in Blood")?;
    let lacks = "\"$real\" --version <left | grep -v upgrade-any-socket-name; exit";
    puts_between(&here, &programs.rust, lacks)?;
    let said = run(&["upgrade"])?;
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(
        said.err.contains("serves no socket but one called"),
        "{said:?}"
    );
    types("still there")?;
    installs(&here, &programs.rust)?;
    run(&["upgrade"])?.ok();
    assert!(is(server.id(), &programs.rust)?);
    types("in Rust again")?;
    run(&["server", "stop", "--yes"])?.ok();
    server.wait()?;
    Ok(())
}
