//! A device whose grant has a right that the owner approves each time.

use std::error::Error;
use std::process::{Child, Stdio};

use serde_json::Value;

use crate::devices::dials;
use crate::line::Computer;
use crate::phone::Paired;
use crate::server::until;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

const ASKS_FIRST: &str = "inventory,observe,input,bind,?signal,?terminate@global";

/// The device wants the block to end.
fn kills(paired: &Paired, at: &str) -> Tested<Child> {
    let block = format!("near/{at}");
    let mut kill = paired.here.command(&["kill", "--yes", "--json", &block]);
    let kill = kill.stdout(Stdio::piped()).stderr(Stdio::piped());
    Ok(kill.spawn()?)
}

/// The one request that waits, once it does.
fn waits(here: &Computer) -> Value {
    until("something waits", || {
        let listed = here.phux(&["approvals", "--json"]).ok()?.json();
        listed["approvals"].as_array()?.first().cloned()
    })
}

#[test]
fn it_waits_for_the_word_of_the_owner() -> Tested {
    let mut paired = Paired::at(Computer::socket, |_| Ok(ASKS_FIRST.to_owned()))?;
    let here = &paired.here;
    let config = here.home.path().join(".config/phux/config.toml");
    dials(
        &config,
        "near",
        &format!("quic://{}", paired.quic),
        &paired.trust,
    )?;
    let made = here.phux(&["spawn", "--json", "--session", "work", "--", "cat"])?;
    let at = format!("@{}", made.json()["terminal_id"]);

    // Without a word of its own it asks nobody.
    let said = here.phux(&["kill", &format!("near/{at}")])?;
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("--yes"), "{said:?}");
    let listed = here.phux(&["approvals", "--json"])?.json();
    assert_eq!(listed["approvals"], serde_json::json!([]));

    for (says, is_done) in [("deny", false), ("approve", true)] {
        let kill = kills(&paired, &at)?;
        let asked = waits(here);
        assert_eq!(asked["requester"]["credential_id"], *paired.device);
        let shown = asked["says"].as_str().ok_or("no words")?;
        assert!(shown.contains(&at), "{asked}");
        here.does(&["snapshot", &at])?;

        let id = asked["id"].as_str().ok_or("no id")?;
        // It can not say yes to itself.
        let own = here.phux(&["approve", "--yes", "--json", "--remote", "near", id])?;
        assert_ne!(own.code, Some(0), "{own:?}");
        let mut words = vec![says, "--json", id];
        if is_done {
            words.push("--yes");
        }
        let decided = here.phux(&words)?.json();
        assert_eq!(
            (&decided["id"], &decided["decision"]),
            (&id.into(), &says.into())
        );
        let killed = kill.wait_with_output()?;
        assert_eq!(killed.status.success(), is_done, "{killed:?}");
        let is_there = here.phux(&["snapshot", &at])?.code == Some(0);
        assert_eq!(is_there, !is_done);
    }
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

/// The process that writes the log, if the server has one for that.
#[cfg(target_os = "linux")]
fn writer_of(server: u32) -> Option<u32> {
    let all = std::fs::read_dir("/proc").ok()?.flatten();
    all.filter_map(|one| one.file_name().to_str()?.parse::<u32>().ok())
        .find(|pid| {
            let read = |what: &str| std::fs::read_to_string(format!("/proc/{pid}/{what}"));
            let parent = format!("PPid:\t{server}\n");
            read("status").is_ok_and(|is| is.contains(&parent))
                && read("cmdline").is_ok_and(|is| is.contains("\0--log\0"))
        })
}

/// What a guest asks for, what it is refused and what the owner decides is in
/// the log, also when the process that writes that is killed and the server is
/// replaced.
#[cfg(target_os = "linux")]
#[test]
fn what_a_guest_does_is_in_the_log_whatever_breaks() -> Tested {
    let mut paired = Paired::at(Computer::socket, |_| Ok(ASKS_FIRST.to_owned()))?;
    let here = &paired.here;
    let config = here.home.path().join(".config/phux/config.toml");
    let to = format!("quic://{}", paired.quic);
    dials(&config, "near", &to, &paired.trust)?;
    let made = here.phux(&["spawn", "--json", "--session", "work", "--", "cat"])?;
    let at = format!("@{}", made.json()["terminal_id"]);

    let decides = |says: &[&str]| -> Tested {
        let kill = kills(&paired, &at)?;
        let asked = waits(here);
        let id = asked["id"].as_str().ok_or("no id")?;
        here.does(&[says, &[id]].concat())?;
        kill.wait_with_output()?;
        Ok(())
    };
    decides(&["deny", "--json"])?;
    let server = paired.server.id();
    if let Some(writer) = writer_of(server) {
        let writer = nix::unistd::Pid::from_raw(i32::try_from(writer)?);
        nix::sys::signal::kill(writer, nix::sys::signal::Signal::SIGKILL)?;
    }
    let no = here.phux(&["new", "--json", "-s", "mine", "--remote", "near"])?;
    assert_ne!(no.code, Some(0), "{no:?}");
    here.does(&["upgrade", "--json"])?;
    decides(&["approve", "--yes", "--json"])?;
    here.stops()?;
    paired.server.wait()?;

    here.does(&["audit", "verify"])?;
    let told = here.phux(&["audit", "tail", "--json", "-n", "1000"])?.out;
    let mut all: Vec<Value> = told
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    // What a killed writer did not confirm is said again to the next one, so it
    // can be there twice, of the same moment.
    let mut seen = std::collections::HashSet::new();
    all.retain(|one| {
        let same = ["ts", "kind", "action", "target", "detail"].map(|of| one[of].to_string());
        seen.insert(same)
    });
    let count = |kind: &str, action: &str, outcome: &str| {
        let same = |one: &&Value| {
            let is = |field: &str, text: &str| one[field].as_str() == Some(text);
            let by = one["actor"]["credential"] == *paired.device || kind == "approval.decided";
            is("kind", kind) && is("action", action) && is("outcome", outcome) && by
        };
        all.iter().filter(same).count()
    };
    assert_eq!(count("approval.held", "APPLY", "held"), 2, "{told}");
    assert_eq!(count("approval.decided", "APPLY", "rejected"), 1, "{told}");
    assert_eq!(count("approval.decided", "APPLY", "approved"), 1, "{told}");
    assert_eq!(count("command", "APPLY close", "allowed"), 1, "{told}");
    assert!(count("command.refused", "APPLY", "denied") >= 2, "{told}");
    assert!(count("connection.open", "open", "allowed") >= 2, "{told}");
    let missing = |one: &Value| one["action"] == "missing" || one["action"] == "old";
    assert!(!all.iter().any(missing), "{told}");
    Ok(())
}
