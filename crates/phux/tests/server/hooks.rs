//! What the person's hooks hear, and as whom they run.

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use phux_protocol::v2::client::Showing;

use crate::cli::{phux, with};
use crate::client::Client;
use crate::person::configure;
use crate::server::{Server, until};

type Tested = Result<(), Box<dyn Error>>;

/// Hooks that write down what they were told, a line for each.
const EVENTS: [&str; 5] = [
    "after-new-pane",
    "pane-exit",
    "client-attached",
    "client-detached",
    "focus-changed",
];

fn hooks() -> String {
    let say = "echo $PHUX_EVENT,$PHUX_TERMINAL_ID,$PHUX_SESSION,$PHUX_EXIT_CODE >> $HOME/heard";
    let hook =
        |event| format!("[[hooks.{event}]]\naction = {{ kind = \"run\", command = \"{say}\" }}\n");
    EVENTS.iter().map(hook).collect()
}

pub fn hears(home: &Path, line: &str) {
    until(line, || {
        let heard = std::fs::read_to_string(home.join("heard")).ok()?;
        heard.lines().any(|had| had == line).then_some(())
    });
}

/// A session as requests name it.
fn key(server: &Server, name: &str) -> Result<phux_protocol::v2::SessionKey, Box<dyn Error>> {
    let listed = phux(server, &["ls", "--json", name]).json();
    let key = listed["sessions"][0]["key"].clone();
    Ok(serde_json::from_value(key)?)
}

/// It has the variables of the block that it is about, as a daemon from there
/// would, and never was in it.
#[test]
fn a_hook_is_no_daemon_from_a_block() -> Tested {
    let home = tempfile::tempdir()?;
    let phux_is = crate::server::built("phux");
    let phux_is = phux_is.display();
    let run = format!("{phux_is} relaunch @$PHUX_TERMINAL_ID >part 2>&1; mv part $HOME/again");
    let hook = format!("[[hooks.pane-exit]]\naction = {{ kind = \"run\", command = \"{run}\" }}\n");
    configure(home.path(), &hook)?;
    let server = Server::at(home);
    let made = phux(&server, &["spawn", "--retain", "--", "true"]);
    made.ok();
    let again = server.home.path().join("again");
    let again = until("the hook ran", || std::fs::read_to_string(&again).ok());
    assert!(again.contains("--approve-raw"), "{again}");
    Ok(())
}

/// Else it would act in the name of the person.
#[test]
fn a_hook_of_a_server_that_was_started_in_another_phux_is_still_known() -> Tested {
    let home = tempfile::tempdir()?;
    let phux_is = crate::server::built("phux");
    let run = format!(
        "{} mail read; echo $? >part; mv part $HOME/read",
        phux_is.display()
    );
    let hook = format!("[[hooks.pane-exit]]\naction = {{ kind = \"run\", command = \"{run}\" }}\n");
    configure(home.path(), &hook)?;
    let inside = home.path().join("inside");
    let script = format!(
        "#!/bin/sh\nexport PHUX_TERMINAL_ID=7 PHUX_TERMINAL_SERVER=/another/phux2.sock\nexec {} \"$@\"\n",
        phux_is.display()
    );
    std::fs::write(&inside, script)?;
    std::fs::set_permissions(&inside, std::fs::Permissions::from_mode(0o700))?;
    let server = Server::run_by(home, &inside);
    phux(&server, &["spawn", "--", "true"]).ok();
    let read = server.home.path().join("read");
    let read = until("the hook ran", || std::fs::read_to_string(&read).ok());
    assert_eq!(read, "2\n");
    Ok(())
}

/// What a server finds as it starts, and the pane that it opens first, are no
/// news. So each hook runs once for what happens while the server is there.
#[test]
fn a_hook_hears_nothing_of_how_a_server_begins_and_ends() -> Tested {
    let home = tempfile::tempdir()?;
    configure(home.path(), &hooks())?;
    let with_a_pane = home.path().join("with-a-pane");
    let phux_is = crate::server::built("phux");
    let script = format!(
        "#!/bin/sh\nexec {} \"$1\" \"$2\" server --session work\n",
        phux_is.display()
    );
    std::fs::write(&with_a_pane, script)?;
    std::fs::set_permissions(&with_a_pane, std::fs::Permissions::from_mode(0o700))?;
    let mut server = Server::run_by(home, &with_a_pane);
    let mut all = Vec::new();
    for name in ["one", "two"] {
        until("the first pane runs", || {
            let listed = phux(&server, &["ls", "--json", "work"]).json();
            (listed["blocks"][0]["state"] == "running").then_some(())
        });
        let short = with(&server, name, &["sh", "-c", "read go; exit 3"]);
        phux(&server, &["send-keys", &short, "Enter"]).ok();
        let number = short.trim_start_matches('@');
        for line in [
            format!("after-new-pane,{number},{name},"),
            format!("pane-exit,{number},,3"),
        ] {
            hears(server.home.path(), &line);
            all.push(line);
        }
        server.restart();
    }
    let heard = std::fs::read_to_string(server.home.path().join("heard"))?;
    let mut heard: Vec<_> = heard.lines().collect();
    heard.sort_unstable();
    all.sort_unstable();
    assert_eq!(heard, all);
    Ok(())
}

#[test]
fn a_hook_hears_what_it_did_on_1x() -> Tested {
    let home = tempfile::tempdir()?;
    configure(home.path(), &hooks())?;
    let server = Server::at(home);
    let home = server.home.path();

    let at = with(&server, "work", &["cat"]);
    let number = at.trim_start_matches('@');
    hears(home, &format!("after-new-pane,{number},work,"));

    let work = key(&server, "work")?;
    let mut client = Client::new(&server.socket());
    client.send(Showing {
        session: Some(work),
        tab: None,
        block: Some(serde_json::from_value(
            phux(&server, &["ls", "--json", "work"]).json()["blocks"][0]["id"].clone(),
        )?),
        zoomed: None,
        visible: None,
    });
    hears(home, "client-attached,,work,");
    hears(home, &format!("focus-changed,{number},,"));
    drop(client);
    hears(home, "client-detached,,work,");

    let ends = with(&server, "short", &["sh", "-c", "read go; exit 3"]);
    let go = phux(&server, &["send-keys", &ends, "Enter"]);
    assert_eq!(go.code, Some(0), "{go:?}");
    hears(
        home,
        &format!("pane-exit,{},,3", ends.trim_start_matches('@')),
    );
    let closed = phux(&server, &["kill", "--yes", &at]);
    assert_eq!(closed.code, Some(0), "{closed:?}");
    hears(home, &format!("pane-exit,{number},,"));

    // A command only connects. It shows nothing, so nobody attached.
    let heard = std::fs::read_to_string(home.join("heard"))?;
    let attached = heard
        .lines()
        .filter(|line| line.starts_with("client-attached"));
    assert_eq!(attached.count(), 1, "{heard}");
    Ok(())
}
