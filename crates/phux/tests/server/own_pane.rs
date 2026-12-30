//! What a program in a block is taken for: its mail, its claims and the
//! hooks of the agent that runs there.

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::cli::{claude, phux, phux_command, shows, with};
use crate::person::configure;
use crate::server::{Server, built, until};

type Tested = Result<(), Box<dyn Error>>;

/// What `line` printed as JSON in the shell of block `at`, where `$phux` is phux.
fn typed(server: &Server, at: &str, line: &str) -> Result<Value, Box<dyn Error>> {
    let file = server.home.path().join("said");
    let phux_is = format!("phux={}", built("phux").display());
    let line = format!("{phux_is}; ({line}) >{} 2>&1", file.display());
    phux(server, &["run", "--timeout", "30", at, &line]);
    let said = std::fs::read_to_string(&file)?;
    serde_json::from_str(&said).map_err(|why| format!("{line}: {why}: {said}").into())
}

#[test]
fn a_program_in_a_block_has_its_mail_and_its_claims() -> Tested {
    let server = Server::new();
    let at = with(&server, "work", &["sh"]);
    phux(&server, &["mail", "send", &at, "-t", "work", "-m", "go on"]).ok();
    let read = typed(&server, &at, "$phux mail read --json")?;
    assert_eq!(read["reader"], at.as_str(), "{read}");
    assert_eq!(read["mail"][0]["body"], "go on", "{read}");
    let claimed = typed(&server, &at, "$phux claim take --json .")?;
    assert_eq!(claimed["holder"], at.as_str(), "{claimed}");
    let status = typed(&server, &at, "$phux status --json")?;
    assert_eq!(status["pane_problem"], Value::Null, "{status}");
    Ok(())
}

#[test]
fn a_link_names_the_block_it_is_asked_in_or_the_one_that_is_meant() -> Tested {
    let server = Server::new();
    let at = with(&server, "work", &["sh"]);
    let other = with(&server, "other", &["cat"]);
    let own = typed(&server, &at, "$phux pane link --json")?;
    let link = format!("phux://pane/{at}");
    assert_eq!(own, serde_json::json!({"id": at, "link": link}));
    let named = phux(&server, &["pane", "link", "other"]);
    named.ok();
    assert_eq!(named.out, format!("phux://pane/{other}\n"));
    for link in [named.out.trim(), "phux://session/other"] {
        phux(&server, &["snapshot", link]).ok();
    }
    let bad = phux(&server, &["snapshot", "--json", "phux://pane/other"]);
    assert_eq!(bad.refusal().0, "invalid_selector");
    let none = phux(&server, &["pane", "link", "--json", "@99"]);
    assert_eq!(none.refusal().0, "no_such_target");
    Ok(())
}

/// A program keeps the variable when it leaves the block it was started in.
#[test]
fn one_that_left_its_block_is_not_taken_for_it() -> Tested {
    let server = Server::new();
    let at = with(&server, "work", &["sh"]);
    let mut left = phux_command(server.home.path(), &server.socket());
    left.env("PHUX_TERMINAL_ID", at.trim_start_matches('@'));
    let read = left.args(["mail", "read", "--json"]).output()?;
    assert_eq!(read.status.code(), Some(2), "{read:?}");
    Ok(())
}

/// A server with a block for a shell, and another that ran a command. Only a
/// person may have that run again.
struct Asking {
    server: Server,
    shell: String,
}

impl Asking {
    fn new() -> Result<Self, Box<dyn Error>> {
        let server = Server::new();
        let shell = with(&server, "work", &["sh"]);
        let spawn = ["spawn", "--retain", "--session", "work", "--"];
        let made = phux(&server, &[&spawn[..], &["true"]].concat());
        // It asks once who began it ($1) is gone.
        let script = format!(
            "cd {}\nwhile kill -0 $1 2>/dev/null; do :; done\n\
             phux={}\n$phux whoami --json >who 2>&1\n\
             $phux relaunch {} >part 2>&1\nmv part again\n",
            server.home.path().display(),
            built("phux").display(),
            made.out.trim()
        );
        std::fs::write(server.home.path().join("ask"), script)?;
        Ok(Self { server, shell })
    }

    /// A line that starts it by `how`, and is over at once.
    fn line(&self, how: &str) -> String {
        let ask = self.server.home.path().join("ask");
        format!("{how} sh {} $$ </dev/null >/dev/null 2>&1 &", ask.display())
    }

    fn in_the_block(&self, line: &str) -> Result<String, Box<dyn Error>> {
        let begins = self.server.home.path().join("begins");
        std::fs::write(&begins, line)?;
        let line = format!("sh {}", begins.display());
        phux(
            &self.server,
            &["run", "--timeout", "30", &self.shell, &line],
        )
        .ok();
        self.answer()
    }

    fn outside(&self, line: &str) -> Result<String, Box<dyn Error>> {
        let mut shell = Command::new("/bin/sh");
        let shell = shell.env_clear().env("PATH", "/usr/bin:/bin");
        let shell = shell.env("HOME", self.server.home.path());
        let shell = shell.env("PHUX_SOCKET", self.server.socket());
        assert!(shell.args(["-c", line]).status()?.success());
        self.answer()
    }

    /// What it was told. That it is in no block was seen each time.
    fn answer(&self) -> Result<String, Box<dyn Error>> {
        let home = self.server.home.path();
        let again = home.join("again");
        let said = until("it has asked", || std::fs::read_to_string(&again).ok());
        std::fs::remove_file(again)?;
        let who = std::fs::read_to_string(home.join("who"))?;
        let who: Value = serde_json::from_str(&who)?;
        let place = (&who["pane"], &who["pane_doubt"]);
        assert_eq!(place, (&Value::Null, &Value::Null), "{who}");
        Ok(said)
    }
}

const IS_NOBODY: &str = "not a program that was started in a block";
const IS_A_PERSON: &str = "--approve-raw";
/// In a process session of its own. Only then does it let go of the pipe of a
/// browser, whose end is the end of all that is still in the browser's group.
const DAEMON: &str =
    "perl -MPOSIX -e 'POSIX::setsid(); POSIX::close(3); POSIX::close(4); exec @ARGV'";

/// The creator of any kind of block, and a job of its own that is a daemon.
#[test]
fn what_a_creator_starts_is_not_the_person() -> Tested {
    let asking = Asking::new()?;
    let home = asking.server.home.path();
    let socket = asking.server.socket();
    // The first is no daemon, and asks once the shell that began it is gone.
    for how in ["", DAEMON] {
        let begins = home.join("begins");
        std::fs::write(&begins, asking.line(how))?;
        let script = format!(
            "export PHUX_SOCKET={}; sh {}; exec cat",
            socket.display(),
            begins.display()
        );
        let mut creator = phux_command(home, &socket);
        let creator = creator.args(["creator", "run", "--", "sh", "-c", &script]);
        let mut creator = creator.spawn()?;
        let said = asking.answer();
        creator.kill()?;
        creator.wait()?;
        let said = said?;
        assert!(said.contains(IS_NOBODY), "{how}: {said}");
    }
    Ok(())
}

/// The server starts what makes pages, and that starts the browser.
#[test]
fn what_the_browser_of_a_page_starts_is_not_the_person() -> Tested {
    let asking = Asking::new()?;
    let home = asking.server.home.path();
    let browser = home.join("browser");
    configure(
        home,
        &format!("[defaults]\nbrowser = [\"/bin/sh\", {browser:?}]\n"),
    )?;
    // The first asks while all above it run. No process has the number that it
    // waits for.
    let itself = format!("sh {} 999999999", home.join("ask").display());
    for line in [itself, asking.line(DAEMON)] {
        std::fs::write(&browser, &line)?;
        let page = ["spawn", "--app", "chrome", "--browser", "http://a.invalid/"];
        let _ = phux(&asking.server, &page);
        let said = asking.answer()?;
        assert!(said.contains(IS_NOBODY), "{line}: {said}");
    }
    Ok(())
}

#[test]
fn a_daemon_from_a_block_is_not_the_person() -> Tested {
    let asking = Asking::new()?;
    let daemon = asking.line(DAEMON);
    let said = asking.in_the_block(&daemon)?;
    assert!(said.contains(IS_NOBODY), "{said}");
    let said = asking.outside(&daemon)?;
    assert!(said.contains(IS_A_PERSON), "{said}");
    Ok(())
}

/// Somebody who goes to this server from a pane of another phux has the number
/// of that pane beside the socket of this server.
#[test]
fn one_in_a_block_of_another_phux_is_the_person() -> Tested {
    let asking = Asking::new()?;
    let other = Server::new();
    let shell = with(&other, "elsewhere", &["sh"]);
    let how = format!("env PHUX_SOCKET={}", asking.server.socket().display());
    let begins = other.home.path().join("begins");
    std::fs::write(&begins, asking.line(&how))?;
    let line = format!("sh {}", begins.display());
    phux(&other, &["run", "--timeout", "30", &shell, &line]).ok();
    let said = asking.answer()?;
    assert!(said.contains(IS_A_PERSON), "{said}");
    Ok(())
}

/// The desktop app does this at its start (`left_pane` in blood/desktop), in a
/// process session of its own.
#[cfg(target_os = "linux")]
#[test]
fn an_app_that_starts_itself_outside_of_the_block_is_the_persons() -> Tested {
    let asking = Asking::new()?;
    let app = asking.line(&format!("{DAEMON} env -u PHUX_TERMINAL_ID"));
    let said = asking.in_the_block(&app)?;
    assert!(said.contains(IS_A_PERSON), "{said}");
    Ok(())
}

/// The system starts it, and gives it all that the block's program had.
#[cfg(target_os = "macos")]
#[test]
fn an_app_opened_from_a_block_is_the_persons() -> Tested {
    let asking = Asking::new()?;
    let home = asking.server.home.path();
    let app = home.join("Ask.app/Contents");
    std::fs::create_dir_all(app.join("MacOS"))?;
    let entry = |key: &str, value: &str| format!("<key>{key}</key><string>{value}</string>");
    let about = [
        entry("CFBundleIdentifier", "dev.phux.test.ask"),
        entry("CFBundleExecutable", "ask"),
        entry("CFBundlePackageType", "APPL"),
    ];
    let about = about.concat();
    std::fs::write(
        app.join("Info.plist"),
        format!("<plist version=\"1.0\"><dict>{about}</dict></plist>"),
    )?;
    let program = app.join("MacOS/ask");
    let mark = home.join("mark");
    // No process has the number that it waits for.
    let script = format!(
        "#!/bin/sh\necho $PHUX_TERMINAL_ID >{}\nexec sh {} 999999\n",
        mark.display(),
        home.join("ask").display()
    );
    std::fs::write(&program, script)?;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))?;
    let said = asking.in_the_block(&format!("open {}", home.join("Ask.app").display()))?;
    assert!(said.contains(IS_A_PERSON), "{said}");
    // Else it says nothing about how such an app is told apart.
    let mark = std::fs::read_to_string(mark)?;
    assert_eq!(mark.trim(), asking.shell.trim_start_matches('@'));
    Ok(())
}

/// A sandbox that gives a program process numbers of its own, as agents run
/// their commands in. `None` where this machine allows none.
#[expect(clippy::print_stderr, reason = "a test that did not run says so")]
fn sandbox() -> Option<&'static str> {
    const BOX: &str = "bwrap --dev-bind / / --unshare-user --unshare-pid --unshare-net \
                       --new-session --die-with-parent --proc /proc";
    let mut words = BOX.split(' ').filter(|word| !word.is_empty());
    let tried = Command::new(words.next()?).args(words).arg("true").output();
    let is_allowed = tried.is_ok_and(|tried| tried.status.success());
    if !is_allowed {
        eprintln!("not run, without a bwrap that works");
    }
    is_allowed.then_some(BOX)
}

#[test]
fn a_program_in_a_sandbox_is_the_block_it_was_started_in() -> Tested {
    let Some(sandbox) = sandbox() else {
        return Ok(());
    };
    let server = Server::new();
    let at = with(&server, "work", &["sh"]);
    let other = with(&server, "other", &["sh"]);
    let boxed = |line: &str| typed(&server, &at, &format!("{sandbox} $phux {line}"));
    phux(&server, &["mail", "send", &at, "-t", "work", "-m", "go on"]).ok();
    let read = boxed("mail read --json")?;
    assert_eq!(read["reader"], at.as_str(), "{read}");
    assert_eq!(read["mail"][0]["body"], "go on", "{read}");
    let claimed = boxed("claim take --json .")?;
    assert_eq!(claimed["holder"], at.as_str(), "{claimed}");
    let who = boxed("whoami --json")?;
    assert_eq!(who["pane"], at.as_str(), "{who}");
    let number = other.trim_start_matches('@');
    let line = format!("PHUX_TERMINAL_ID={number} {sandbox} $phux claim take --json /other");
    let claimed = typed(&server, &at, &line)?;
    assert_eq!(claimed["error"]["code"], "usage_error", "{claimed}");
    Ok(())
}

/// The server is in a container here, and who asks is not.
#[test]
fn one_whom_the_server_cannot_place_is_not_taken_for_the_person() -> Tested {
    let Some(sandbox) = sandbox() else {
        return Ok(());
    };
    let home = tempfile::tempdir()?;
    let inside = home.path().join("inside");
    let server = built("phux");
    let script = format!("#!/bin/sh\nexec {sandbox} {} \"$@\"\n", server.display());
    std::fs::write(&inside, script)?;
    std::fs::set_permissions(&inside, std::fs::Permissions::from_mode(0o700))?;
    let server = Server::run_by(home, &inside);

    let who = phux(&server, &["whoami", "--json"]).json();
    assert!(who["pane"].is_null(), "{who}");
    assert!(who["pane_doubt"].is_string(), "{who}");
    let runs = ["spawn", "--retain", "--", "sh", "-c", "echo ran >> ran"];
    let made = phux(&server, &runs);
    let at = made.out.trim();
    let ran = || std::fs::read_to_string(server.home.path().join("ran")).unwrap_or_default();
    until("it ran", || (ran() == "ran\n").then_some(()));
    let refused = until("it ended", || {
        let said = phux(&server, &["relaunch", at]);
        (!said.err.contains("still running")).then_some(said)
    });
    assert!(
        refused.err.contains("can't tell which program"),
        "{refused:?}"
    );
    assert_eq!(ran(), "ran\n");
    Ok(())
}

/// What was printed before it may be a secret.
#[test]
fn an_agent_can_be_read_from_where_it_began() {
    let server = Server::new();
    let claude = claude(&server);
    let at = with(&server, "work", &["sh"]);
    let typed = |line: &str| phux(&server, &["send-keys", &at, line, "Enter"]).ok();
    typed("echo be''fore");
    shows(&server, &at, "before");
    typed(&claude);
    let since = || phux(&server, &["snapshot", "--since-agent", &at]);
    until("the agent is seen", || {
        (since().code == Some(0)).then_some(())
    });
    typed("echo la''ter");
    shows(&server, &at, "later");
    let read = since();
    let is_its_own = read.out.contains("later") && !read.out.contains("before");
    assert!(is_its_own, "{read:?}");
}

/// The scripts of the plugin, with payloads as Claude Code writes them.
#[test]
fn the_hooks_of_claude_tell_a_2_0_server_what_it_does() -> Tested {
    let server = Server::new();
    let at = with(&server, "work", &["sh"]);
    let here = std::env::var_os("CARGO_MANIFEST_DIR").ok_or("cargo says where it is")?;
    let scripts = Path::new(&here).join("../../integrations/claude/scripts");
    let hook = |arm: &str, event: &str| {
        let line = format!(
            r#"export PHUX_AGENT_PHUX_BIN=$phux
echo '{{"session_id":"abc","hook_event_name":"{event}","prompt":"go"}}' |
sh {}/phux-hook.sh {arm}
$phux agent show --json"#,
            scripts.display()
        );
        typed(&server, &at, &line)
    };
    let agent = |said: Value| said["agents"][0].clone();
    let started = agent(hook("start", "SessionStart")?);
    assert_eq!(started["agent"]["kind"], "claude", "{started}");
    assert_eq!(started["agent_session"]["provider"], "claude", "{started}");
    let working = agent(hook("working", "UserPromptSubmit")?);
    assert_eq!(working["state"], "working", "{working}");
    let done = agent(hook("done", "Stop")?);
    assert_eq!(done["state"], "done", "{done}");
    let ended = agent(hook("clear", "SessionEnd")?);
    assert_eq!(ended["agent_session"], Value::Null, "{ended}");
    Ok(())
}

/// The hook of an agent says where it runs before the agent does anything.
#[test]
fn an_agent_hears_where_it_starts() {
    let server = Server::new();
    let path = built("phux").into_string().unwrap();
    let hook = format!("{path} skill session-start; exec cat");
    let at = with(&server, "work", &["sh", "-c", &hook]);
    let says = format!("runs inside phux pane {at} in session 'work'");
    until("it says so", || {
        let shown = phux(&server, &["snapshot", "--unwrap", &at]).out;
        shown.contains(&says).then_some(())
    });
}
