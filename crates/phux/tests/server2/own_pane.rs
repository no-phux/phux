//! What a program in a 2.0 block is taken for: its mail, its claims and the
//! hooks of the agent that runs there.

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::cli::{claude, phux, phux_command, shows, with};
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

/// A daemon that a program in a block begins. It is in no block, and is not
/// taken for the person either; one that begins outside is.
#[test]
fn a_daemon_from_a_block_is_not_the_person() -> Tested {
    let server = Server::new();
    let at = with(&server, "work", &["sh"]);
    let spawn = ["spawn", "--retain", "--session", "work", "--"];
    let made = phux(&server, &[&spawn[..], &["true"]].concat());
    let ended = made.out.trim();
    // It goes on once who began it is gone, in a process session of its own.
    let daemon = server.home.path().join("daemon");
    let script = "while kill -0 $1 2>/dev/null; do :; done\n\
                  $2 whoami --json >who.part 2>&1\n\
                  $2 relaunch $3 >again 2>&1\n\
                  mv who.part who\n";
    std::fs::write(&daemon, script)?;
    let begins = |to: &str| {
        let own_session = "perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV'";
        let phux = built("phux");
        let words = format!("daemon {to} {} {ended}", phux.display());
        format!("{own_session} sh {words} </dev/null >/dev/null 2>&1 &")
    };
    let heard = |file: &str| std::fs::read_to_string(server.home.path().join(file));
    let after = || until("it is done", || heard("who").ok());

    let line = format!(
        "cd {} && sh -c \"{}\"",
        server.home.path().display(),
        begins("\\$\\$")
    );
    phux(&server, &["run", "--timeout", "30", &at, &line]).ok();
    let who: Value = serde_json::from_str(&after())?;
    assert_eq!(
        (&who["pane"], &who["pane_doubt"]),
        (&Value::Null, &Value::Null),
        "{who}"
    );
    let again = heard("again")?;
    assert!(
        again.contains("not a program that was started in a block"),
        "{again}"
    );

    std::fs::remove_file(server.home.path().join("who"))?;
    let mut outside = Command::new("/bin/sh");
    let outside = outside.env_clear().env("PATH", "/usr/bin:/bin");
    let outside = outside.env("HOME", server.home.path());
    let outside = outside.env("PHUX_SOCKET", server.socket());
    let began = outside
        .current_dir(server.home.path())
        .args(["-c", &begins("$$")]);
    assert!(began.status()?.success());
    after();
    let again = heard("again")?;
    assert!(again.contains("--approve-raw"), "{again}");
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
    let server = built("phux2-server");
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
