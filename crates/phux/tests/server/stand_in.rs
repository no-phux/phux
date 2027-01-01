//! A computer that joined a hub while 1.x had the port there: after 1.x has
//! stopped, so that the port it wrote down is closed, and while only the hub's
//! 2.0 server is away.

use std::error::Error;
use std::net::{SocketAddr, UdpSocket};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::line::Computer;
use crate::paired;
use crate::server::{until, until_within};

/// A free port, with a free one beside it.
fn two_free() -> Result<(SocketAddr, SocketAddr), Box<dyn Error>> {
    loop {
        let own = UdpSocket::bind("127.0.0.1:0")?;
        let at = own.local_addr()?;
        let beside = SocketAddr::new(at.ip(), at.port().saturating_add(2));
        if UdpSocket::bind(beside).is_ok() {
            return Ok((at, beside));
        }
    }
}

/// Its 2.0 server, with the port `own`.
fn serves(hub: &Computer, own: &str) -> std::io::Result<Child> {
    hub.command(&["server", "--session", "work", "--quic", own])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

/// `far` joins the hub, which knows it as `name` and is at `at`.
fn joins(
    far: &Computer,
    hub: &Computer,
    name: &str,
    at: &str,
    how: &[&str],
) -> Result<(), Box<dyn Error>> {
    let ticket = [&["host", "ticket", name, "--hub", at, "--json"], how].concat();
    let ticket = hub.phux(&ticket)?;
    assert_eq!(ticket.code, Some(0), "{ticket:?}");
    let code = ticket.json()["join_code"]
        .as_str()
        .ok_or("no code")?
        .to_owned();
    let join = far.command(&[&["host", "join"], how, &["-"]].concat());
    let joined = paired::output_with_stdin(join, code.as_bytes());
    assert!(joined.status.success(), "{joined:?}");
    Ok(())
}

#[test]
fn a_joined_computer_finds_its_hub_after_1x_has_stopped() -> Result<(), Box<dyn Error>> {
    let (hub, far) = (Computer::new()?, Computer::new()?);
    paired::write_paired_policy(&hub.home.path().join(".config/phux/config.toml"));
    let (own, beside) = two_free()?;
    let (own, beside) = (own.to_string(), beside.to_string());
    let mut server = serves(&hub, &own)?;
    until("its port", || {
        let status = hub.phux(&["status", "--json"]).ok()?;
        let status = (status.code == Some(0)).then(|| status.json())?;
        status["remote_listeners"][0]["bound"]
            .as_bool()?
            .then_some(())
    });

    joins(&far, &hub, "box", &own, &[])?;
    let config = far.home.path().join(".config/phux/config.toml");
    let written = std::fs::read_to_string(&config)?;
    assert!(written.contains(&own), "{written}");
    std::fs::write(&config, written.replace(&own, &beside))?;

    let mut other = far.starts(&["--session", "there"])?;
    until("the joined computer at its hub", || {
        let listed = hub.phux(&["ls", "box"]).ok()?;
        listed.out.contains("there").then_some(())
    });
    // Mail and claims go the same way, each with a dial of its own.
    let said = far.phux(&["claim", "list"])?;
    assert!(!said.err.contains("no answer"), "{said:?}");

    far.stops()?;
    hub.stops()?;
    other.wait()?;
    server.wait()?;
    Ok(())
}

/// Meanwhile the port below is that of 1.x, which knows the same computers. It
/// can't use the link, and has the mail and claims in the same store.
#[test]
fn a_joined_computer_comes_back_to_a_hub_that_restarts_beside_1x() -> Result<(), Box<dyn Error>> {
    let (hub, far, mailer) = (Computer::new()?, Computer::new()?, Computer::new()?);
    paired::write_paired_policy(&hub.home.path().join(".config/phux/config.toml"));
    let (own, beside) = two_free()?;
    let (own, beside) = (own.to_string(), beside.to_string());
    std::fs::create_dir_all(hub.old().parent().ok_or("no folder")?)?;
    let mut old = hub
        .in_1x(&["server", "--session", "old", "--hub", "--quic", &own])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let old_status = || {
        let said = hub.in_1x(&["status", "--json"]).output().ok()?;
        serde_json::from_slice::<Value>(&said.stdout).ok()
    };
    // What must stay as it is. Its port is among them.
    let old_is = || {
        let status = old_status()?;
        let is = ["pid", "sessions", "satellite_terminals", "remote_listeners"];
        let is = is.map(|key| status[key].clone());
        is[3][0]["bound"].as_bool()?.then_some(is)
    };
    let before = until("the port of 1.x", old_is);

    let open = format!("quic {beside} for {own} while that port is kept for phux 1.x");
    let is_open = || {
        let said = hub.phux(&["status"]).ok()?;
        said.out.contains(&open).then_some(())
    };
    let mut server = serves(&hub, &own)?;
    until("the port beside it", is_open);
    let mut other = far.starts(&["--session", "there"])?;
    joins(&far, &hub, "full", &beside, &[])?;
    joins(&mailer, &hub, "box", &beside, &["--mail-only"])?;
    let is_linked = || {
        let listed = hub.phux(&["ls", "full"]).ok()?;
        listed.out.contains("there").then_some(())
    };
    until("the joined computer at its hub", is_linked);
    // Else 1.x would not know the computer, and refuse it.
    let reload = hub.in_1x(&["config", "reload"]).output()?;
    assert!(reload.status.success(), "{reload:?}");

    hub.stops()?;
    server.wait()?;
    until_within(Duration::from_secs(60), "the uplink at 1.x", || {
        let away = old_status()?["unreachable"].to_string();
        away.contains("full speaks protocol 2").then_some(())
    });
    let id = "1".repeat(32);
    let mail = ["mail", "send", "hub/boss", "-m", "hello", "-t", "one"];
    let mail = [&mail[..], &["--as", "w", "--operation-id", &id, "--json"]].concat();
    let sent = mailer.phux(&mail)?;
    assert_eq!(sent.code, Some(0), "{sent:?}");
    mailer.does(&["claim", "take", "/there", "--as", "w"])?;

    let mut server = serves(&hub, &own)?;
    until("the port beside it again", is_open);
    // It dials again after half a minute at most.
    until_within(Duration::from_secs(60), "the uplink at 2.0", is_linked);
    let (sent, again) = (sent.json(), mailer.phux(&mail)?.json());
    assert_eq!(sent["replayed"], false, "{sent}");
    assert_eq!(again["replayed"], true, "{again}");
    assert_eq!(again["mail"]["id"], sent["mail"]["id"]);
    let read = hub.phux(&["mail", "read", "--as", "boss"])?;
    assert_eq!(read.out.matches("hello").count(), 1, "{read:?}");
    for (at, holder) in [(&hub, "box/w"), (&mailer, "w")] {
        let claims = at.phux(&["claim", "list", "--json"])?.json()["claims"].clone();
        assert_eq!(claims.as_array().map(Vec::len), Some(1), "{claims}");
        assert_eq!(claims[0]["holder"], holder, "{claims}");
    }
    assert_eq!(old_is().ok_or("no 1.x server")?, before);

    let stop = hub.in_1x(&["kill", "--server"]).output()?;
    assert!(stop.status.success(), "{stop:?}");
    old.wait()?;
    far.stops()?;
    hub.stops()?;
    other.wait()?;
    server.wait()?;
    Ok(())
}

/// It wrote down the port that stays, as those did which joined before 2.0 was
/// there. 1.x has it still, and hangs up on a 2.0 computer.
#[test]
fn a_computer_that_joined_on_the_port_of_1x_finds_the_hub_beside_it() -> Result<(), Box<dyn Error>>
{
    let (hub, far) = (Computer::new()?, Computer::new()?);
    paired::write_paired_policy(&hub.home.path().join(".config/phux/config.toml"));
    let (own, beside) = two_free()?;
    let (own, beside) = (own.to_string(), beside.to_string());
    std::fs::create_dir_all(hub.old().parent().ok_or("no folder")?)?;
    let mut old = hub
        .in_1x(&["server", "--session", "old", "--hub", "--quic", &own])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    until("the port of 1.x", || {
        let said = hub.in_1x(&["status", "--json"]).output().ok()?;
        let status = serde_json::from_slice::<Value>(&said.stdout).ok()?;
        status["remote_listeners"][0]["bound"]
            .as_bool()?
            .then_some(())
    });
    let mut server = serves(&hub, &own)?;
    let open = format!("quic {beside} for {own} while that port is kept for phux 1.x");
    until("the port beside it", || {
        let said = hub.phux(&["status"]).ok()?;
        said.out.contains(&open).then_some(())
    });
    joins(&far, &hub, "box", &beside, &[])?;
    let config = far.home.path().join(".config/phux/config.toml");
    let written = std::fs::read_to_string(&config)?;
    assert!(written.contains(&beside), "{written}");
    std::fs::write(&config, written.replace(&beside, &own))?;

    // 1.x refuses it first, and then knows it and has no use for it.
    for knows in [false, true] {
        if knows {
            let reload = hub.in_1x(&["config", "reload"]).output()?;
            assert!(reload.status.success(), "{reload:?}");
        }
        let mut other = far.starts(&["--session", "there"])?;
        until_within(Duration::from_secs(20), "the computer at its hub", || {
            let listed = hub.phux(&["ls", "box"]).ok()?;
            listed.out.contains("there").then_some(())
        });
        far.stops()?;
        other.wait()?;
    }

    // To join again at the other port changes the entry, or mail would not
    // know which of the two to take.
    joins(&far, &hub, "box", &beside, &[])?;
    let written = std::fs::read_to_string(&config)?;
    assert_eq!(written.matches("[[uplink]]").count(), 1, "{written}");
    assert!(written.contains(&beside), "{written}");
    far.does(&["claim", "take", "/there", "--as", "w"])?;

    let stop = hub.in_1x(&["kill", "--server"]).output()?;
    assert!(stop.status.success(), "{stop:?}");
    old.wait()?;
    hub.stops()?;
    server.wait()?;
    Ok(())
}

/// Whoever waits there goes on, though the computer is away for a moment.
#[test]
fn waits_outlast_an_upgrade_of_the_hub() -> Result<(), Box<dyn Error>> {
    // phux in Rust does not do it yet.
    if std::env::var_os("PHUX_TEST_SERVER").is_none() {
        return Ok(());
    }
    let (here, there) = (Computer::new()?, Computer::new()?);
    paired::write_paired_policy(&here.home.path().join(".config/phux/config.toml"));
    let own = two_free()?.0.to_string();
    let mut servers = [serves(&here, &own)?, there.starts(&["--session", "work"])?];
    until("its port", || {
        let status = here.phux(&["status", "--json"]).ok()?;
        let status = (status.code == Some(0)).then(|| status.json())?;
        status["remote_listeners"][0]["bound"]
            .as_bool()?
            .then_some(())
    });
    joins(&there, &here, "box", &own, &[])?;
    until("the link", || {
        (here.phux(&["ls", "box"]).ok()?.code == Some(0)).then_some(())
    });
    let spawned = there.phux(&["spawn", "--json", "--session", "work", "--", "/bin/cat"])?;
    let cat = format!("@{}", spawned.json()["terminal_id"]);
    let far = format!("box/{cat}");

    let begins = |args: &[&str]| {
        let mut command = here.command(args);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        command.spawn()
    };
    let go = there.home.path().join("go");
    let line = "touch began; while [ ! -f go ]; do sleep 0.1; done; echo it-is-done";
    let line = format!("cd '{}'; {line}", there.home.path().display());
    let waits = [
        begins(&["wait", "--timeout", "90", "--until", "needle", &far])?,
        begins(&["run", "--timeout", "90", "box/@1", &line])?,
        begins(&[
            "ask",
            "--wait",
            "--timeout",
            "90",
            "--id",
            "go",
            &far,
            "Go?",
        ])?,
    ];
    until("the command", || {
        there.home.path().join("began").exists().then_some(())
    });
    until("the question", || {
        let open = there.phux(&["agent", "questions", &cat]).ok()?;
        open.out.contains("Go?").then_some(())
    });
    here.does(&["upgrade"])?;
    std::fs::write(go, "")?;
    there.does(&["agent", "answer", "--id", "go", "--text", "yes", &cat])?;
    there.does(&["send-keys", &cat, "needle", "Enter"])?;
    for (child, told) in waits.into_iter().zip(["", "it-is-done", "yes"]) {
        let ended = child.wait_with_output()?;
        assert!(ended.status.success(), "{told}: {ended:?}");
        let out = String::from_utf8(ended.stdout)?;
        assert!(out.contains(told), "{out}");
    }

    // It is away for good: a wait has only its own time.
    let began = Instant::now();
    let late = begins(&[
        "ask",
        "--wait",
        "--timeout",
        "8",
        "--id",
        "late",
        &far,
        "Late?",
    ])?;
    until("the last question", || {
        let open = there.phux(&["agent", "questions", &cat]).ok()?;
        open.out.contains("Late?").then_some(())
    });
    there.stops()?;
    let late = late.wait_with_output()?;
    assert_eq!(late.status.code(), Some(124), "{late:?}");
    assert!(began.elapsed() < Duration::from_secs(30));
    here.stops()?;
    for server in &mut servers {
        server.wait()?;
    }
    Ok(())
}
