//! What a program in a 2.0 block is taken for: its mail, its claims and the
//! hooks of the agent that runs there.

use std::error::Error;
use std::path::Path;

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
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../integrations/claude/scripts");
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
