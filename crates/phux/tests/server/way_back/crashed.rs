//! What outlives a server that was killed, or is known to the next one from the
//! records alone: that one did not begin it, and hands all of it on, both ways.

use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::Duration;

use serde_json::Value;

use crate::box_there::stands_in;
use crate::guests::Tested;
use crate::line::Computer;
use crate::server::until;

use super::{Programs, crosses, installs, is, makes, says, shows};

const AGENT: &str = r#"schema_version = 1
id = "acme"
display_name = "Acme"
kind = "terminal-agent"
[session_identity]
mode = "native-or-phux"
native_env = "PHUX_ACME_SESSION_ID"
restore = "external-cli"
resume_args = ["--resume", "${PHUX_AGENT_SESSION_ID}"]
[agent_identity]
name = "acme"
kind = "acme"
[launch]
command = ["/bin/sh", "${PHUX_PLUGIN_ROOT}/agent.sh"]
working_directory = "workspace"
"#;

/// An agent, which writes how it was started, and a computer that is linked.
fn configures(home: &Path) -> Tested {
    let plugin = home.join("plugin");
    std::fs::create_dir_all(plugin.join("integrations"))?;
    let manifest = plugin.join("phux-plugin.toml");
    std::fs::write(
        &manifest,
        "id = 'test.acme'\nname = 'Acme'\nversion = '0.1.0'\nmin_phux_version = '0.0.2'\n",
    )?;
    std::fs::write(plugin.join("integrations/acme.toml"), AGENT)?;
    std::fs::write(
        plugin.join("agent.sh"),
        "echo \"agent $*\" >> ran\nexec sleep 600\n",
    )?;
    let config = format!(
        "[defaults]\nshell = \"/bin/sh\"\n[[plugins]]\nmanifest = \"{}\"\n\
         [[satellites]]\nname = \"box\"\nendpoint = \"ssh://box\"\n",
        manifest.display()
    );
    crate::person::configure(home, &config)?;
    Ok(())
}

fn starts(here: &Computer) -> Tested<Child> {
    let child = here
        .command(&["server", "--session", "work"])
        .env("PHUX_SSH", here.home.path().join("ssh"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    until("the server", || {
        (here.phux(&["ls"]).ok()?.code == Some(0)).then_some(())
    });
    Ok(child)
}

/// Like the crash of a computer, but for what runs beside the server.
fn crashes(here: &Computer, server: &mut Child) -> Tested {
    server.kill()?;
    server.wait()?;
    *server = starts(here)?;
    Ok(())
}

#[test]
fn what_was_there_before_a_crash_goes_along() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let (near, far) = (programs.computer()?, programs.computer()?);
    let home = near.home.path();
    let mut there = far.starts(&["--session", "work"])?;
    let over_there = format!("box/{}", makes(&far, "there", &["/bin/cat"])?);
    stands_in(home, &far.command(&[]));
    configures(home)?;
    let mut server = starts(&near)?;

    let agent = home.join("plugin/agent.sh");
    let agent = makes(
        &near,
        "agent",
        &["/bin/sh", agent.to_str().ok_or("no text")?],
    )?;
    let mut ran = vec!["agent".to_owned()];
    let has_run = |all: &[String]| {
        until(&format!("{all:?}"), || {
            let ran = std::fs::read_to_string(home.join("ran")).ok()?;
            let ran: Vec<_> = ran.lines().map(str::trim).collect();
            assert!(ran.len() <= all.len(), "{ran:?} and not {all:?}");
            (ran == all).then_some(())
        });
    };
    has_run(&ran);
    let opens = ["agent", "session", "open", "--provider", "acme"];
    near.does(&[&opens[..], &["--native-id", "one", &agent]].concat())?;

    let place = crate::share::place()?;
    let plans = place.path().join("plans");
    std::fs::create_dir(&plans)?;
    std::fs::write(plans.join("a.txt"), "shared")?;
    near.does(&["share", "create", plans.to_str().ok_or("no text")?])?;
    std::fs::write(home.join("plan.md"), "# A plan\n")?;
    let tile = says(&near, &["show", "plan.md"])?.trim().to_owned();

    let mut step = 0;
    let mut all_there = |ran: &[String]| -> Tested {
        step += 1;
        let word = format!("step-{step}");
        has_run(ran);
        near.does(&["send-keys", &over_there, &word, "Enter"])?;
        shows(&near, &over_there, &word);
        std::fs::write(plans.join("b.txt"), &word)?;
        assert_eq!(says(&near, &["share", "read", "plans", "a.txt"])?, "shared");
        assert_eq!(says(&near, &["share", "read", "plans", "b.txt"])?, word);
        until("the plan", || {
            let said = near.phux(&["snapshot", &tile]).ok()?;
            said.out.contains("A plan").then_some(())
        });
        Ok(())
    };
    all_there(&ran)?;
    for next in [&programs.blood, &programs.blood, &programs.rust] {
        crashes(&near, &mut server)?;
        ran.push("agent --resume one".to_owned());
        all_there(&ran)?;
        crosses(&near, server.id(), next)?;
        all_there(&ran)?;
    }
    // And the one that it went back to knows it all from the records too.
    crashes(&near, &mut server)?;
    ran.push("agent --resume one".to_owned());
    all_there(&ran)?;
    near.stops()?;
    server.wait()?;
    far.stops()?;
    there.wait()?;
    Ok(())
}

fn lines(here: &Computer) -> Tested<Vec<String>> {
    let read: Value = serde_json::from_str(&says(here, &["chat", "read", "talk", "--json"])?)?;
    let lines = read["lines"].as_array().ok_or("no lines")?;
    let said = lines.iter().filter_map(|line| line["said"].as_str());
    Ok(said.map(str::to_owned).collect())
}

/// What has that name somewhere in there.
fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    let mut all = std::fs::read_dir(folder).ok()?.flatten();
    all.find_map(|one| match one.file_type() {
        _ if one.file_name() == name => Some(one.path()),
        Ok(kind) if kind.is_dir() => find(&one.path(), name),
        _ => None,
    })
}

/// How a chat was started can't be read any more. To a server in Blood it goes all
/// the same, as its program says everything itself. The one in Rust would refuse
/// it, so its person is asked first.
#[test]
fn a_chat_of_which_nobody_knows_the_start() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    installs(&here, &programs.blood)?;
    let mut server = starts(&here)?;
    here.does(&["chat", "new", "talk", "--json"])?;
    here.does(&["chat", "send", "talk", "-m", "first"])?;
    server.kill()?;
    server.wait()?;
    let state = here.home.path().join("state");
    let store = find(&state, "v2.sqlite3").ok_or("no store")?;
    let changed = rusqlite::Connection::open(store)?.execute(
        "UPDATE payloads SET options = x'00' WHERE options_format LIKE '%chat%'",
        [],
    )?;
    assert_eq!(changed, 1);
    server = starts(&here)?;
    here.does(&["chat", "send", "talk", "-m", "before"])?;
    crosses(&here, server.id(), &programs.blood)?;
    here.does(&["chat", "send", "talk", "-m", "after"])?;
    assert_eq!(lines(&here)?, ["first", "before", "after"]);

    installs(&here, &programs.rust)?;
    let said = here.phux(&["upgrade"])?;
    assert!(said.err.contains("it would end talk"), "{said:?}");
    assert!(is(server.id(), &programs.blood)?, "{said:?}");
    for (answer, next) in [("n", &programs.blood), ("y", &programs.rust)] {
        assert_eq!(lines(&here)?, ["first", "before", "after"]);
        let mut asks = here.at_a_terminal("upgrade", &[]);
        let names = ["talk", "nobody knows how this chat was started", "[y/N]"];
        asks.await_painted(&names, Duration::from_secs(20));
        asks.send(format!("{answer}\r").as_bytes());
        asks.wait_exit(Duration::from_secs(30));
        assert!(is(server.id(), next)?, "{answer}");
    }
    // It ended, and its file is kept.
    let folder = find(&state, "chats").ok_or("no chats")?;
    let file = std::fs::read_dir(folder)?.next().ok_or("no chat")??;
    let kept = std::fs::read_to_string(file.path())?;
    for line in ["first", "before", "after"] {
        assert!(kept.contains(line), "{line}: {kept}");
    }
    here.stops()?;
    server.wait()?;
    Ok(())
}
